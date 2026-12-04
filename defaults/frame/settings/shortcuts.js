const ESCAPE_HATCH = "ctrl-alt-shift-escape";
const MODIFIERS = ["control", "alt", "shift", "platform", "function"];
const MODIFIER_KEYS = ["shift", "control", "alt", "platform", "function"];
const MODIFIER_ALIASES = new Map([
  ["ctrl", "control"],
  ["alt", "alt"],
  ["shift", "shift"],
  ["fn", "function"],
  ["cmd", "platform"],
  ["super", "platform"],
  ["win", "platform"],
]);
const DISPLAY_MODIFIERS = {
  control: ["⌃", "Ctrl"],
  alt: ["⌥", "Alt"],
  shift: ["⇧", "⇧"],
  platform: ["⌘", "Super"],
  function: ["Fn", "Fn"],
};
const KEY_LABELS = new Map([
  ["escape", "Esc"],
  ["pageup", "Page Up"],
  ["pagedown", "Page Down"],
]);

const LEGACY_PREFIXES = [["project.", "space."], ["context.", "tab."]];
const LAYOUT_COMMANDS = new Set(["layout.toggle", "layout.show", "layout.hide", "layout.resize", "layout.select"]);
const BUILTIN_COMMANDS = new Set([
  "app.help", "app.reset", "space.new", "space.focus", "tab.new", "terminal.search",
  ...LAYOUT_COMMANDS,
]);

function knownCommands(commands) {
  return commands ?? BUILTIN_COMMANDS;
}

function plainObject(value) {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const prototype = Object.getPrototypeOf(value);
  return prototype === Object.prototype || prototype === null;
}

function parseStroke(stroke, mac) {
  const parts = String(stroke).split("-");
  const held = new Set();
  let key;
  for (let index = 0; index < parts.length; index++) {
    const part = parts[index];
    const lower = part.replace(/[A-Z]/g, (letter) => letter.toLowerCase());
    const modifier = lower === "secondary" ? (mac ? "platform" : "control") : MODIFIER_ALIASES.get(lower);
    if (modifier) {
      held.add(modifier);
      continue;
    }
    if (index === parts.length - 1) {
      if (part === "") {
        key = "-";
      } else {
        key = lower;
        if (/^[A-Z]$/.test(part)) held.add("shift");
      }
      continue;
    }
    if (parts[index + 1] === "" && stroke.endsWith("-")) {
      key = "-";
      break;
    }
    if (parts[index + 1].length > 1 && parts[index + 1].startsWith(">")) {
      key = part;
      index++;
      continue;
    }
    return null;
  }
  if (key === undefined) {
    key = MODIFIER_KEYS.find((modifier) => held.has(modifier));
    if (key === undefined) return null;
    held.delete(key);
  }
  return { key, held };
}

function canonicalStroke(stroke, mac) {
  const parsed = parseStroke(stroke, mac);
  if (!parsed) return String(stroke).toLowerCase();
  return [...MODIFIERS.filter((modifier) => parsed.held.has(modifier)), parsed.key].join("-");
}

export function normalizeKeyChord(value, mac = false) {
  return String(value ?? "").split(/\s+/u).filter(Boolean).map((stroke) => canonicalStroke(stroke, mac)).join(" ");
}

function displayStroke(stroke, mac) {
  const parsed = parseStroke(stroke, mac);
  if (!parsed) return stroke;
  const first = [...parsed.key][0] ?? "";
  const key = KEY_LABELS.get(parsed.key) ?? DISPLAY_MODIFIERS[parsed.key]?.[mac ? 0 : 1] ?? first.toUpperCase() + parsed.key.slice(first.length);
  const labels = MODIFIERS.filter((modifier) => parsed.held.has(modifier)).map((modifier) => DISPLAY_MODIFIERS[modifier][mac ? 0 : 1]);
  return labels.join(mac ? "" : " ") + (labels.length && !mac ? " " : "") + key;
}

export function formatShortcut(value, mac) {
  return String(value ?? "").split(/\s+/u).filter(Boolean).map((stroke) => displayStroke(stroke, mac)).join(", ");
}

function commandName(action) {
  return typeof action === "string" ? action.split(":", 1)[0] : "";
}

export function normalizeAction(action, commands) {
  commands = knownCommands(commands);
  if (plainObject(action)) {
    if (typeof action.command !== "string") return action;
    return { ...action, command: normalizeAction(action.command, commands) };
  }
  if (typeof action !== "string") return action;
  if (action === "mod.open:start") return "tab.new";
  for (const [oldPrefix, newPrefix] of LEGACY_PREFIXES) {
    if (!action.startsWith(oldPrefix)) continue;
    const renamed = `${newPrefix}${action.slice(oldPrefix.length)}`;
    if (commands.has(commandName(renamed)) && !commands.has(commandName(action))) return renamed;
  }
  return action;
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
  // shortcut: Without a mods() API, the browser cannot identify bindings for removed mods.
  else if (command.includes(".")) type = "mod";
  return { type, command, args: {} };
}

function invalidObjectAction(action, command, commands) {
  return !command.trim() || (commands.size > 0 && !commands.has(command))
    || Object.keys(action).some((field) => field !== "command" && field !== "args")
    || (action.args != null && !plainObject(action.args));
}

function reservedEntry() {
  return {
    scope: "global",
    keys: ESCAPE_HATCH,
    action: "app.reset",
    rawAction: "app.reset",
    actionInfo: { type: "reserved", command: "app.reset", args: {} },
    detail: "reset Herdr",
    summary: "reset Herdr",
    formattedMac: formatShortcut(ESCAPE_HATCH, true),
    formatted: formatShortcut(ESCAPE_HATCH, false),
    locked: true,
  };
}

export function parseKeysConfig(text, errorText, commands, mac = false) {
  commands = knownCommands(commands);
  const externalError = errorText?.trim() ? errorText : null;
  const invalid = (message) => ({ entries: [reservedEntry()], locked: true, error: externalError ?? message });
  let root;
  try {
    root = text == null ? {} : JSON.parse(text);
  } catch (error) {
    return invalid(`keys.json is invalid JSON: ${String(error.message ?? error)}`);
  }
  if (!plainObject(root)) return invalid("keys.json root must be an object");
  const entries = [];
  const reserved = normalizeKeyChord(ESCAPE_HATCH, mac);
  for (const [scope, bindings] of Object.entries(root)) {
    if (!plainObject(bindings)) return invalid(`${scope} must be an object`);
    for (const [keys, rawAction] of Object.entries(bindings)) {
      const normalized = normalizeAction(rawAction, commands);
      const info = actionInfo(normalized, commands);
      const detail = actionDetail(normalized, info);
      const entry = {
        scope,
        keys,
        action: plainObject(normalized) ? normalized.command : normalized,
        rawAction,
        actionInfo: info,
        detail,
        summary: detail ?? (info.command || "Invalid action").replace(/[._]/g, " "),
        formattedMac: formatShortcut(keys, true),
        formatted: formatShortcut(keys, false),
        locked: false,
      };
      if (info.type === "unknown" || (info.type === "object" && invalidObjectAction(normalized, info.command, commands))) {
        entry.issue = { message: "Invalid binding action" };
      }
      if (!keys.trim() || keys.trim().split(/\s+/u).some((stroke) => !parseStroke(stroke, mac))) {
        entry.issue = { message: "Invalid shortcut" };
      }
      if (normalizeKeyChord(keys, mac) === reserved) {
        entry.issue = { message: "Blocked by the system-reserved app.reset shortcut" };
      }
      entries.push(entry);
    }
  }
  entries.push(reservedEntry());
  return { entries, locked: externalError !== null, error: externalError };
}

export function computeOverrides(entries, activeLayout, mac = false) {
  const activeScope = `layout:${activeLayout}`;
  const chord = (entry) => normalizeKeyChord(entry.keys, mac);
  const activeKeys = new Set();
  const focusScopes = new Map();
  for (const entry of entries) {
    if (entry.locked || entry.issue) continue;
    if (entry.scope === activeScope) activeKeys.add(chord(entry));
    if (entry.scope === "terminal" || (entry.scope.startsWith("mod:") && entry.scope.length > 4)) {
      const key = chord(entry);
      if (!focusScopes.has(key)) focusScopes.set(key, new Set());
      focusScopes.get(key).add(entry.scope);
    }
  }
  return entries.map((entry) => {
    if (entry.locked || entry.issue || (entry.scope !== "global" && entry.scope !== activeScope)) return entry;
    if (entry.scope === "global" && entry.actionInfo.type === "terminal") return entry;
    const key = chord(entry);
    const focuses = focusScopes.get(key);
    const overrideText = entry.scope === "global" && activeKeys.has(key) ? `Overridden by ${activeScope}` : undefined;
    const focusOverrideText = focuses ? `Overridden in focus: ${[...focuses].join(", ")}` : undefined;
    return { ...entry, overrideText, focusOverrideText };
  });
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

export function filterShortcuts(entries, query, scope, mac = false) {
  const wanted = query.trim().toLowerCase();
  return entries.filter((entry) => {
    if (scope === "Issues" ? !entry.issue : scope !== "All" && entry.scope !== scope) return false;
    if (!wanted) return true;
    return [
      entry.keys,
      normalizeKeyChord(entry.keys, mac),
      mac ? entry.formattedMac : entry.formatted,
      entry.action,
      typeof entry.rawAction === "string" ? entry.rawAction : entry.rawAction?.command,
      entry.summary,
      entry.scope,
      entry.issue?.message,
    ].filter(Boolean).some((value) => String(value).toLowerCase().includes(wanted));
  });
}

export function buildScopePills(entries) {
  const scopes = [...new Set(entries.map((entry) => entry.scope))].filter((scope) => scope !== "global" && scope !== "terminal").sort();
  return ["All", "global", "terminal", ...scopes, ...(entries.some((entry) => entry.issue) ? ["Issues"] : [])];
}
