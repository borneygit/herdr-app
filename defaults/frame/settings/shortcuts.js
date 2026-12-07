const ESCAPE_HATCH = "ctrl-alt-shift-escape";
const LAYOUT_COMMANDS = new Set(["layout.toggle", "layout.show", "layout.hide", "layout.resize", "layout.select"]);

function plainObject(value) {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const prototype = Object.getPrototypeOf(value);
  return prototype === Object.prototype || prototype === null;
}

function commandName(action) {
  return typeof action === "string" ? action.split(":", 1)[0] : "";
}

function actionDetail(action, { type, command: name, args }) {
  if (type === "send") return `type ${JSON.stringify(action.slice(5))}`;
  if (type === "terminal") return "let the terminal handle the key";
  const argument = typeof action === "string" ? action.slice(name.length + 1) : "";
  const detail = argument || (Object.keys(args).length ? JSON.stringify(args) : "");
  return detail ? `${name.replace(/[._]/g, " ")} ${detail}` : null;
}

function actionInfo(action, commands) {
  if (plainObject(action)) {
    return {
      type: "object",
      command: typeof action.command === "string" ? action.command : "",
      args: plainObject(action.args) ? action.args : {},
    };
  }
  const command = commandName(action);
  let type = "unknown";
  if (typeof action === "string" && action.startsWith("send:")) type = "send";
  else if (action === "terminal") type = "terminal";
  else if (commands.has(command)) type = "command";
  else if (command.includes(".")) type = "mod";
  return { type, command, args: {} };
}

function reservedEntry(normalizeKeyChord) {
  const chord = normalizeKeyChord?.(ESCAPE_HATCH);
  return {
    scope: "global",
    keys: ESCAPE_HATCH,
    normalized: chord?.normalized,
    label: chord?.label ?? ESCAPE_HATCH,
    action: "app.reset",
    rawAction: "app.reset",
    actionInfo: { type: "reserved", command: "app.reset", args: {} },
    detail: "reset Herdr",
    summary: "reset Herdr",
    locked: true,
  };
}

export function parseKeysConfig(text, errorText, { commands, validateKeysText, normalizeKeyChord }) {
  const externalError = errorText?.trim() ? errorText : null;
  const reserved = reservedEntry(normalizeKeyChord);
  const invalid = (message) => ({ entries: [reserved], locked: true, error: externalError ?? message });
  if (typeof validateKeysText !== "function" || typeof normalizeKeyChord !== "function") {
    return invalid("Shortcut validator unavailable; editing is disabled");
  }
  let root;
  try {
    root = text == null ? {} : JSON.parse(text);
  } catch (error) {
    return invalid(`keys.json is invalid JSON: ${String(error.message ?? error)}`);
  }
  if (!plainObject(root)) return invalid("keys.json root must be an object");
  let native;
  try {
    native = validateKeysText(text ?? "{}");
  } catch (error) {
    return invalid(`Shortcut validation failed: ${String(error?.message ?? error)}`);
  }
  if (!Array.isArray(native?.entries)) return invalid("Shortcut validator returned an invalid result");
  const byKey = new Map(native.entries.map((entry) => [JSON.stringify([entry.section, entry.keys]), entry]));
  const entries = [];
  for (const [scope, bindings] of Object.entries(root)) {
    if (!plainObject(bindings)) return invalid(`${scope} must be an object`);
    for (const [keys, rawAction] of Object.entries(bindings)) {
      const compiled = byKey.get(JSON.stringify([scope, keys]));
      if (!compiled) return invalid(native.error ?? "Shortcut validator omitted a binding");
      const { normalized, label, resolvedAction, error } = compiled;
      const info = actionInfo(resolvedAction, commands);
      const detail = actionDetail(resolvedAction, info);
      entries.push({
        scope,
        keys,
        normalized,
        label: label || keys,
        action: plainObject(resolvedAction) ? info.command : resolvedAction,
        rawAction,
        actionInfo: info,
        detail,
        summary: detail ?? (info.command || "Invalid action").replace(/[._]/g, " "),
        locked: keys === ESCAPE_HATCH && resolvedAction === "app.reset",
        ...(error ? { issue: { message: error } } : {}),
      });
    }
  }
  if (!native.loadable && !entries.some((entry) => entry.issue)) return invalid(native.error);
  entries.push(reserved);
  return { entries, locked: externalError !== null, error: externalError };
}

export function computeOverrides(entries, activeLayout) {
  const activeScope = `layout:${activeLayout}`;
  const participates = (entry) => !entry.locked && entry.normalized && entry.normalized !== ESCAPE_HATCH
    && (entry.actionInfo.type === "object" || !entry.issue);
  const activeKeys = new Set();
  const focusScopes = new Map();
  for (const entry of entries) {
    if (!participates(entry)) continue;
    if (entry.scope === activeScope) activeKeys.add(entry.normalized);
    if (entry.scope === "terminal" || (entry.scope.startsWith("mod:") && entry.scope.length > 4)) {
      const key = entry.normalized;
      if (!focusScopes.has(key)) focusScopes.set(key, new Set());
      focusScopes.get(key).add(entry.scope);
    }
  }
  return entries.map((entry) => {
    if (!participates(entry) || (entry.scope !== "global" && entry.scope !== activeScope)) return entry;
    if (entry.scope === "global" && entry.actionInfo.type === "terminal") return entry;
    const key = entry.normalized;
    const focuses = focusScopes.get(key);
    const overrideText = entry.scope === "global" && activeKeys.has(key) ? `Overridden by ${activeScope}` : undefined;
    const focusOverrideText = focuses ? `Overridden in focus: ${[...focuses].join(", ")}` : undefined;
    return { ...entry, overrideText, focusOverrideText };
  });
}

function cloneKeysRoot(text) {
  const root = text == null ? {} : JSON.parse(text);
  if (!plainObject(root)) throw new Error("keys.json root must be an object");
  for (const [scope, bindings] of Object.entries(root)) {
    if (!plainObject(bindings)) throw new Error(`${scope} must be an object`);
  }
  return root;
}

export function findChordConflicts(entries, scope, normalized, exceptKeys) {
  if (!normalized || normalized === ESCAPE_HATCH) return [];
  return entries.filter((entry) => entry.scope === scope && !entry.locked
    && entry.keys !== exceptKeys && entry.normalized === normalized);
}

export function patchKeysText(text, { scope, oldKeys, keys, action, remove = false }, normalizeKeyChord) {
  const root = cloneKeysRoot(text);
  if (!scope) throw new Error("A shortcut scope is required");
  const findRawKey = (map, targetKey) => {
    if (Object.hasOwn(map, targetKey)) return targetKey;
    const normalized = normalizeKeyChord(targetKey).normalized;
    if (!normalized) return undefined;
    return Object.keys(map).find((candidate) => normalizeKeyChord(candidate).normalized === normalized);
  };
  const bindings = Object.hasOwn(root, scope) ? root[scope] : undefined;
  if (remove) {
    if (!bindings) return JSON.stringify(root, null, 2) + "\n";
    if (!plainObject(bindings)) throw new Error(`${scope} must be an object`);
    const old = oldKeys ?? keys;
    const raw = findRawKey(bindings, old);
    if ((raw === ESCAPE_HATCH && bindings[raw] === "app.reset") || (raw === undefined && old === ESCAPE_HATCH)) {
      throw new Error("The system escape hatch cannot be changed");
    }
    if (raw !== undefined) delete bindings[raw];
    if (scope !== "global" && Object.keys(bindings).length === 0) delete root[scope];
    return JSON.stringify(root, null, 2) + "\n";
  }
  const chord = normalizeKeyChord(keys);
  if (!chord.ok) throw new Error(chord.error ?? "Invalid shortcut");
  if (chord.normalized === ESCAPE_HATCH) throw new Error("The system escape hatch cannot be changed");
  const target = bindings ?? {};
  if (oldKeys != null && oldKeys !== keys) {
    const raw = findRawKey(target, oldKeys);
    if (raw !== undefined) delete target[raw];
  }
  return JSON.stringify({ ...root, [scope]: { ...target, [keys]: action } }, null, 2) + "\n";
}

export function resetLayoutOverrides(text, activeLayout) {
  const root = cloneKeysRoot(text);
  delete root[`layout:${activeLayout}`];
  return JSON.stringify(root, null, 2) + "\n";
}

export function collectLayoutIndex(tree) {
  const nodes = [];
  const stacks = [];
  const children = Object.create(null);
  const visit = (node, parent) => {
    if (!plainObject(node)) return;
    if (typeof node.id === "string" && node.id) {
      nodes.push(node.id);
      if (node.type === "stack") stacks.push(node.id);
      if (parent) (children[parent] ??= []).push(node.id);
    }
    if (Array.isArray(node.children)) {
      for (const child of node.children) visit(child, node.id);
    }
  };
  visit(tree, null);
  return { nodes, stacks, children };
}

export function diagnoseLayoutBindings(entries, tree, activeLayout) {
  if (!tree) return entries;
  const index = collectLayoutIndex(tree);
  const activeScope = `layout:${activeLayout}`;
  return entries.map((entry) => {
    if (entry.locked || entry.issue || entry.overrideText || (entry.scope.startsWith("layout:") && entry.scope !== activeScope)) return entry;
    const { command, args, type } = entry.actionInfo;
    if (!LAYOUT_COMMANDS.has(command)) return entry;
    const argument = type === "command" && entry.action.startsWith(`${command}:`) ? entry.action.slice(command.length + 1) : undefined;
    const issue = (message) => ({ ...entry, issue: { message, layout: true } });
    const hasId = (id) => typeof id === "string" && id.length > 0;
    if (command === "layout.select") {
      const stack = args.stack ?? argument;
      const child = args.child;
      if (!hasId(stack)) return issue("layout.select needs a stack ID");
      if (!index.stacks.includes(stack)) return issue(`layout.select target "${stack}" is not a stack in this layout`);
      if (!hasId(child)) return issue("layout.select needs a child ID; use an object binding with stack and child");
      if (!index.children[stack]?.includes(child)) return issue(`layout.select child "${child}" is not a direct child of "${stack}"`);
      return entry;
    }
    const node = args.id ?? argument;
    if (!hasId(node)) return issue(`${command} needs a layout node ID`);
    if (index.nodes.includes(node)) return entry;
    const missing = `Layout node "${node}" is missing from the active layout`;
    return issue(command === "layout.resize" ? `${missing}. You can ignore this if the ID names a dynamic pane.` : missing);
  });
}

export function filterShortcuts(entries, query, scope, normalizeKeyChord) {
  const trimmed = query.trim();
  const wanted = trimmed.toLowerCase();
  if (!wanted) {
    return entries.filter((entry) => (scope === "Issues" ? Boolean(entry.issue) : scope === "All" || entry.scope === scope));
  }
  const dashQuery = wanted.replace(/\+/g, "-");
  const joinedChord = wanted.replace(/[\s+]+/g, "-");
  const normalizedQueries = new Set([...new Set([trimmed.replace(/\+/g, "-"), dashQuery, joinedChord])]
    .map((candidate) => normalizeKeyChord?.(candidate)?.normalized).filter(Boolean));
  const tokens = wanted.split(/\s+/).filter(Boolean);
  return entries.filter((entry) => {
    if (scope === "Issues" ? !entry.issue : scope !== "All" && entry.scope !== scope) return false;
    if (normalizedQueries.has(entry.normalized)) return true;
    const keyFields = [
      entry.keys,
      entry.keys.replace(/-/g, "+"),
      entry.normalized,
      entry.label,
    ].filter(Boolean).map((value) => String(value).toLowerCase());
    const textFields = [
      entry.action,
      typeof entry.rawAction === "string" ? entry.rawAction : entry.rawAction?.command,
      entry.summary,
      entry.detail,
      entry.scope,
      entry.issue?.message,
    ].filter(Boolean).map((value) => String(value).toLowerCase());
    if (keyFields.some((value) => value.includes(wanted) || value.includes(dashQuery))) return true;
    if (textFields.some((value) => value.includes(wanted))) return true;
    return tokens.length > 1 && tokens.every((token) => textFields.some((value) => value.includes(token)));
  });
}

export function buildScopePills(entries) {
  const scopes = [...new Set(entries.map((entry) => entry.scope))].filter((scope) => scope !== "global" && scope !== "terminal").sort();
  return ["All", "global", "terminal", ...scopes, ...(entries.some((entry) => entry.issue) ? ["Issues"] : [])];
}
