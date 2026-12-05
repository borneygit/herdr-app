import { test, expect } from "bun:test";
import { readFile } from "node:fs/promises";
import {
  buildScopePills,
  collectLayoutIndex,
  computeOverrides,
  diagnoseLayoutBindings,
  filterShortcuts,
  formatShortcut,
  findChordConflicts,
  normalizeAction,
  normalizeKeyChord,
  patchKeysText,
  parseKeysConfig,
  resetLayoutOverrides,
} from "../defaults/frame/settings/shortcuts.js";

const commands = new Set([
  "app.help", "space.new", "space.focus", "tab.new", "terminal.search",
  "layout.toggle", "layout.show", "layout.hide", "layout.resize", "layout.select",
]);
const parse = (config: object, error: string | null = null) => parseKeysConfig(JSON.stringify(config), error, commands);

test("normalizes and formats modifier order, secondary, dashes, and sequences", () => {
  expect(normalizeKeyChord("SHIFT-secondary-K CTRL-S", true)).toBe("shift-platform-k control-shift-s");
  expect(normalizeKeyChord("CMD-shift-k ctrl-shift-s", true)).toBe(normalizeKeyChord("secondary-K CTRL-S", true));
  expect(normalizeKeyChord("shift-secondary-k", false)).toBe("control-shift-k");
  expect(normalizeKeyChord("CTRL--", false)).toBe("control--");
  expect(formatShortcut("secondary-k ctrl-shift-s", true)).toBe("⌘K, ⌃⇧S");
  expect(formatShortcut("secondary-k ctrl-shift-s", false)).toBe("Ctrl K, Ctrl ⇧ S");
  expect(normalizeKeyChord("ctrl-alt-shift-platform-fn-a")).toBe("control-alt-shift-platform-function-a");
  expect(normalizeKeyChord("ctrl-platform-a")).toBe("control-platform-a");
  expect(normalizeKeyChord("control-function-a")).toBe("control-function-a");
});

test("parses every supported action and protects the reserved escape hatch", () => {
  const result = parse({
    global: {
      "ctrl-a": "app.help",
      "ctrl-b": { command: "layout.resize", args: { id: "sidebar", px: 240 } },
      "ctrl-c": "send:\u0003",
      "ctrl-d": "editor.save",
      "ctrl-e": "terminal",
      "ALT-Shift-CTRL-ESCAPE": "app.help",
    },
    terminal: { "ctrl-f": "terminal.search" },
    "layout:idea": { "ctrl-a": "layout.toggle:left" },
    "mod:editor": { "ctrl-g": "editor.save" },
  });
  expect(result.error).toBeNull();
  expect(result.locked).toBe(false);
  expect(result.entries.map((entry) => entry.actionInfo.type)).toEqual([
    "command", "object", "send", "mod", "terminal", "command", "command", "command", "mod", "reserved",
  ]);
  expect(result.entries.find((entry) => entry.keys === "ctrl-alt-shift-escape")).toMatchObject({
    locked: true,
    action: "app.reset",
  });
  expect(result.entries.find((entry) => entry.keys === "ALT-Shift-CTRL-ESCAPE")).toMatchObject({
    locked: false,
    issue: { message: "Blocked by the system-reserved app.reset shortcut" },
  });
});

test("invalid actions and shortcuts do not override valid global bindings", () => {
  const invalidActions = {
    "ctrl-a": 42,
    "ctrl-b": { args: {} },
    "ctrl-c": { command: "editor.save", args: {} },
    "ctrl-d": { command: "app.help", extra: true },
    "ctrl-e": { command: "app.help", args: [] },
    "ctrl-f": { command: "app.help", args: 1 },
    "ctrl-g": { command: "app.help", args: "sidebar" },
    "ctrl-h": { command: "app.unknown" },
  };
  const global = Object.fromEntries(Object.keys(invalidActions).map((key) => [key, "app.help"]));
  const { entries } = parse({
    global,
    "layout:idea": {
      ...invalidActions,
      "hyper-a": "app.help",
      "ctrl-i": { command: "app.help" },
      "ctrl-j": { command: "app.help", args: null },
    },
  });
  const scoped = entries.filter((entry) => entry.scope === "layout:idea");
  expect(scoped.map(({ keys, issue }) => [keys, issue?.message])).toEqual([
    ...Object.keys(invalidActions).map((key) => [key, "Invalid binding action"]),
    ["hyper-a", "Invalid shortcut"],
    ["ctrl-i", undefined],
    ["ctrl-j", "Invalid binding action"],
  ]);
  const overrides = computeOverrides(entries, "idea").filter((entry) => entry.scope === "global" && !entry.locked);
  expect(overrides.map(({ keys, overrideText }) => [keys, overrideText])).toEqual(
    Object.keys(global).map((key) => [key, key === "ctrl-a" ? undefined : "Overridden by layout:idea"]),
  );
});

test("maps legacy built-in actions without changing mod commands", async () => {
  const { entries } = parse({ global: {
    "ctrl-a": "context.new",
    "ctrl-b": "project.new",
    "ctrl-c": "mod.open:start",
  } });
  expect(entries.filter((entry) => !entry.locked).map(({ action, actionInfo }) => [action, actionInfo.type]))
    .toEqual([["tab.new", "command"], ["space.new", "command"], ["tab.new", "command"]]);

  const source = await readFile(new URL("../src/keys.rs", import.meta.url), "utf8");
  const current = source.split("pub(crate) fn current(")[1].split("\n}")[0];
  const alternates = [...current.matchAll(/action == "([^"]+)"\s*\{\s*return "([^"]+)"\.into\(\)/g)];
  expect(alternates).toHaveLength(1);
  for (const [, from, to] of alternates) expect(normalizeAction(from, commands)).toBe(to);
  const mappings = [...current.matchAll(/\("(\w+\.)",\s*"(\w+\.)"\)/g)];
  expect(mappings).toHaveLength(2);
  for (const [, oldPrefix, nextPrefix] of mappings) {
    const known = `${nextPrefix}new`;
    expect(commands.has(known)).toBe(true);
    expect(normalizeAction(`${oldPrefix}new:start`, commands)).toBe(`${known}:start`);
  }
  expect(normalizeAction("project.editor.save", commands)).toBe("project.editor.save");
  expect(normalizeAction("project.focus", new Set([...commands, "project.focus"]))).toBe("project.focus");
  expect(normalizeAction({ command: "context.new", args: {} }, commands)).toEqual({ command: "tab.new", args: {} });
});

test("computes focus-aware overrides and filters by query, scope, and issues", () => {
  const { entries } = parse({
    global: { "ctrl-b": "layout.toggle:sidebar", "ctrl-a": "app.help" },
    terminal: { "ctrl-a": "terminal.search" },
    "layout:idea": { "secondary-b": "terminal", "ctrl-a": "layout.show:left" },
    "layout:other": { "ctrl-b": "layout.show:missing" },
    "mod:editor": { "ctrl-a": "editor.save" },
  });
  const overridden = computeOverrides(entries, "idea");
  expect(overridden.find((entry) => entry.scope === "global" && entry.keys === "ctrl-b")).toMatchObject({
    overrideText: "Overridden by layout:idea",
  });
  expect(overridden.find((entry) => entry.scope === "global" && entry.keys === "ctrl-a")).toMatchObject({
    focusOverrideText: "Overridden in focus: terminal, mod:editor",
  });
  expect(overridden.find((entry) => entry.scope === "layout:idea" && entry.keys === "ctrl-a")?.focusOverrideText)
    .toBe("Overridden in focus: terminal, mod:editor");
  expect(computeOverrides(entries, "idea", true).find((entry) => entry.keys === "ctrl-b")?.overrideText).toBeUndefined();
  const withIssue = diagnoseLayoutBindings(overridden, { type: "block", id: "root" }, "idea");
  expect(filterShortcuts(withIssue, "ctrl-b", "global").map((entry) => entry.action)).toEqual(["layout.toggle:sidebar"]);
  expect(filterShortcuts(withIssue, "⌘B", "All", true).map((entry) => entry.scope)).toEqual(["layout:idea"]);
  expect(filterShortcuts(withIssue, "", "Issues").map((entry) => entry.keys)).toEqual(["ctrl-a"]);
  expect(filterShortcuts(withIssue, "terminal", "terminal").map((entry) => entry.action)).toEqual(["terminal.search"]);
  expect(filterShortcuts(withIssue, "layout:other", "All").map((entry) => entry.action)).toEqual(["layout.show:missing"]);
  expect(buildScopePills(withIssue)).toEqual([
    "All", "global", "terminal", "layout:idea", "layout:other", "mod:editor", "Issues",
  ]);
});

test("diagnoses layout commands in short and object forms", () => {
  const tree = {
    type: "row",
    id: "root",
    children: [
      { type: "stack", id: "stack", children: [{ type: "column", id: "child", children: [{ type: "block", id: "grandchild" }] }] },
      { type: "column", id: "sidebar" },
    ],
  };
  expect(collectLayoutIndex(tree)).toMatchObject({ nodes: ["root", "stack", "child", "grandchild", "sidebar"], stacks: ["stack"] });
  const { entries } = parse({
    global: {
      "ctrl-a": "layout.toggle:missing",
      "ctrl-b": { command: "layout.select", args: { stack: "stack", child: "child" } },
      "ctrl-c": { command: "layout.select", args: { stack: "stack", child: "missing" } },
      "ctrl-d": "layout.resize:dynamic-pane",
      "ctrl-e": "layout.hide:sidebar",
      "ctrl-f": { command: "layout.show", args: { id: "missing-show" } },
      "ctrl-g": "layout.select:stack",
      "ctrl-h": { command: "layout.select", args: { stack: "sidebar", child: "child" } },
      "ctrl-i": { command: "layout.toggle", args: { id: "sidebar" } },
      "ctrl-j": { command: "layout.select", args: { stack: "stack", child: "sidebar" } },
      "ctrl-k": { command: "layout.select", args: { stack: "stack", child: "grandchild" } },
    },
    "layout:idea": { "ctrl-a": "terminal" },
    terminal: { "ctrl-f": "terminal" },
    "mod:editor": { "ctrl-f": "editor.save" },
    "layout:other": { "ctrl-l": "layout.hide:missing-other" },
  });
  const diagnostics = diagnoseLayoutBindings(computeOverrides(entries, "idea"), tree, "idea");
  expect(diagnostics.filter((entry) => entry.issue).map((entry) => entry.keys))
    .toEqual(["ctrl-c", "ctrl-d", "ctrl-f", "ctrl-g", "ctrl-h", "ctrl-j", "ctrl-k"]);
  expect(diagnostics.find((entry) => entry.keys === "ctrl-a")?.issue).toBeUndefined();
  expect(diagnostics.find((entry) => entry.keys === "ctrl-d")?.issue?.message).toContain("dynamic pane");
  expect(diagnostics.find((entry) => entry.keys === "ctrl-g")?.issue?.message).toContain("child ID");
  expect(diagnostics.find((entry) => entry.keys === "ctrl-h")?.issue?.message).toContain("not a stack");
  expect(diagnostics.find((entry) => entry.keys === "ctrl-j")?.issue?.message)
    .toBe('layout.select child "sidebar" is not a direct child of "stack"');
  expect(diagnostics.find((entry) => entry.keys === "ctrl-k")?.issue?.message)
    .toBe('layout.select child "grandchild" is not a direct child of "stack"');
});

test("locks invalid JSON, invalid roots, invalid scopes, and keys.error", () => {
  const invalid = parseKeysConfig("{", null, commands);
  expect(invalid.error).toContain("invalid JSON");
  expect(invalid.entries).toHaveLength(1);
  expect(invalid.entries[0]).toMatchObject({ locked: true, action: "app.reset" });
  expect(parseKeysConfig("[]", null, commands).error).toContain("root must be an object");
  expect(parseKeysConfig('{"global": []}', null, commands).error).toContain("global must be an object");
  const fromDisk = parse({ global: { "ctrl-a": "app.help" } }, " disk error\n");
  expect(fromDisk).toMatchObject({
    locked: true,
    error: " disk error\n",
  });
  expect(fromDisk.entries.map((entry) => entry.action)).toEqual(["app.help", "app.reset"]);
  expect(parseKeysConfig('{"global":{"ctrl-a":"app.help"}}', null, commands, false, null)).toMatchObject({
    locked: true,
    error: "Shortcut validator unavailable; editing is disabled",
  });
});

test("uses the injected validator for missing files and native normalized entries", () => {
  const calls: string[] = [];
  const result = parseKeysConfig(null, null, commands, false, (text) => {
    calls.push(text);
    return { ok: true, entries: [{ section: "global", keys: "CTRL-A", normalized: "control-a" }] };
  });
  expect(calls).toEqual(["{}"]);
  expect(result.entries).toHaveLength(1);

  const normalized = parseKeysConfig('{"global":{"ctrl-a":"app.help"}}', null, commands, false,
    () => ({ ok: true, loadable: true, entries: [{ section: "global", keys: "ctrl-a", normalized: "ctrl-a" }] }));
  expect(normalized.entries.find((entry) => entry.keys === "ctrl-a")?.normalized).toBe("control-a");

  const invalid = parseKeysConfig('{"global":{"ctrl-a":"app.help"}}', null, commands, false,
    () => ({ ok: false, entries: [{ section: "global", keys: "ctrl-a", error: "native rejection" }] }));
  expect(invalid.entries.find((entry) => entry.keys === "ctrl-a")?.issue?.message).toBe("native rejection");
});

test("patches missing and scoped files without dropping global bindings", () => {
  const created = patchKeysText(null, { scope: "global", oldKeys: "", keys: "ctrl-a", action: "app.help" });
  expect(JSON.parse(created)).toEqual({ global: { "ctrl-a": "app.help" } });

  const source = '{"global":{"ctrl-a":"app.help"},"layout:idea":{"ctrl-b":"tab.new"}}';
  const removed = patchKeysText(source, { scope: "layout:idea", oldKeys: "ctrl-b", keys: "ctrl-b", remove: true });
  expect(JSON.parse(removed)).toEqual({ global: { "ctrl-a": "app.help" } });
  expect(JSON.parse(resetLayoutOverrides(source, "idea"))).toEqual({ global: { "ctrl-a": "app.help" } });
  expect(JSON.parse(patchKeysText(source, { scope: "global", oldKeys: "CTRL-ALT-SHIFT-ESCAPE", keys: "ctrl-a", remove: true }))).toEqual(JSON.parse(source));
  expect(() => patchKeysText(source, { scope: "global", oldKeys: "", keys: "ctrl-alt-shift-escape", action: "app.help" })).toThrow();
  const userHatch = '{"global":{"SHIFT-CTRL-ALT-ESCAPE":"app.help"}}';
  expect(JSON.parse(patchKeysText(userHatch, { scope: "global", oldKeys: "ctrl-alt-shift-escape", keys: "ctrl-alt-shift-escape", action: "app.help", remove: true }))).toEqual({ global: {} });
  const reorderedReset = parse({ global: { "shift-ctrl-alt-escape": "app.reset" } }).entries.find((entry) => entry.keys === "shift-ctrl-alt-escape");
  expect(reorderedReset).toMatchObject({ locked: false });
  expect(JSON.parse(patchKeysText('{"global":{"shift-ctrl-alt-escape":"app.reset"}}', { scope: "global", oldKeys: "shift-ctrl-alt-escape", keys: "shift-ctrl-alt-escape", action: "app.reset", remove: true }))).toEqual({ global: {} });
  const builtInHatch = '{"global":{"ctrl-alt-shift-escape":"app.reset"}}';
  expect(parse({ global: { "ctrl-alt-shift-escape": "app.reset" } }).entries.find((entry) => entry.keys === "ctrl-alt-shift-escape" && entry.action === "app.reset")).toMatchObject({ locked: true });
  expect(() => patchKeysText(builtInHatch, { scope: "global", oldKeys: "shift-ctrl-alt-escape", keys: "shift-ctrl-alt-escape", action: "app.reset", remove: true })).toThrow();
  expect(() => patchKeysText('{"global":{}}', { scope: "global", oldKeys: "ctrl-alt-shift-escape", keys: "ctrl-alt-shift-escape", remove: true })).toThrow();
});

test("patches the requested raw chord on macOS and removes legacy empty keys", () => {
  const secondary = '{"global":{"ctrl-a":"app.help","secondary-a":"tab.new"}}';
  expect(JSON.parse(patchKeysText(secondary, {
    scope: "global", oldKeys: "secondary-a", keys: "secondary-a", remove: true, mac: true,
  }))).toEqual({ global: { "ctrl-a": "app.help" } });
  expect(JSON.parse(patchKeysText(secondary, {
    scope: "global", oldKeys: "cmd-a", keys: "cmd-a", remove: true, mac: true,
  }))).toEqual({ global: { "ctrl-a": "app.help" } });

  const aliases = '{"global":{"ctrl-cmd-a":"app.help","cmd-ctrl-a":"tab.new"}}';
  expect(JSON.parse(patchKeysText(aliases, {
    scope: "global", oldKeys: "cmd-ctrl-a", keys: "cmd-ctrl-a", remove: true, mac: true,
  }))).toEqual({ global: { "ctrl-cmd-a": "app.help" } });
  expect(JSON.parse(patchKeysText(aliases, {
    scope: "global", oldKeys: "cmd-ctrl-a", keys: "ctrl-h", action: "tab.new", mac: true,
  }))).toEqual({ global: { "ctrl-cmd-a": "app.help", "ctrl-h": "tab.new" } });

  const empty = '{"global":{"":"app.help"}}';
  expect(JSON.parse(patchKeysText(empty, {
    scope: "global", oldKeys: "", keys: "ctrl-h", action: "app.help",
  }))).toEqual({ global: { "ctrl-h": "app.help" } });
  for (const keys of ["", "   ", "\t\n"]) {
    expect(() => patchKeysText("{}", { scope: "global", oldKeys: undefined, keys, action: "app.help" })).toThrow("key shortcut cannot be empty");
  }
});

test("protects normalized same-scope conflicts and masks repaired layout issues", () => {
  const { entries } = parse({ global: { "ctrl-a": "layout.show:missing" }, "layout:idea": { "ctrl-a": "layout.show:sidebar", "shift-ctrl-a": "layout.show:sidebar" } });
  expect(findChordConflicts(entries, "layout:idea", "shift-secondary-a")).toHaveLength(1);
  expect(findChordConflicts(entries, "layout:idea", "SHIFT-CTRL-A", false, "shift-ctrl-a")).toHaveLength(0);
  const aliasEntries = parseKeysConfig(JSON.stringify({ global: { "ctrl-cmd-a": "app.help", "cmd-ctrl-a": "tab.new" } }), null, commands, true).entries;
  expect(findChordConflicts(aliasEntries, "global", "cmd-ctrl-a", true, "ctrl-cmd-a").map((entry) => entry.keys)).toEqual(["cmd-ctrl-a"]);
  const tree = { type: "block", id: "sidebar" };
  const diagnosed = diagnoseLayoutBindings(computeOverrides(entries, "idea"), tree, "idea");
  expect(diagnosed.find((entry) => entry.scope === "global" && entry.keys === "ctrl-a")).toMatchObject({
    overrideText: "Overridden by layout:idea",
  });
  expect(diagnosed.find((entry) => entry.scope === "global" && entry.keys === "ctrl-a")?.issue).toBeUndefined();
});

test("filterShortcuts matches multi-word command queries and + shortcut spellings without false single-letter matches", () => {
  const { entries } = parseKeysConfig(
    JSON.stringify({
      global: {
        "cmd-w": "tab.close",
        "cmd-shift-w": "pane.close",
        "cmd-b": "layout.toggle:sidebar",
      },
    }),
    null,
    new Set([...commands, "pane.close", "tab.close"]),
    true,
  );
  expect(filterShortcuts(entries, "pane close", "All", true).map((e) => e.action)).toEqual(["pane.close"]);
  expect(filterShortcuts(entries, "close pane", "All", true).map((e) => e.action)).toEqual(["pane.close"]);
  expect(filterShortcuts(entries, "cmd+shift+w", "All", true).map((e) => e.action)).toEqual(["pane.close"]);
  expect(filterShortcuts(entries, "shift+cmd+w", "All", true).map((e) => e.action)).toEqual(["pane.close"]);
  expect(filterShortcuts(entries, "cmd shift w", "All", true).map((e) => e.action)).toEqual(["pane.close"]);
  expect(filterShortcuts(entries, "cmd+w", "All", true).map((e) => e.action)).toEqual(["tab.close"]);
  expect(filterShortcuts(entries, "⌘W", "All", true).map((e) => e.action)).toEqual(["tab.close", "pane.close"]);
  expect(filterShortcuts(entries, "⇧⌘W", "All", true).map((e) => e.action)).toEqual(["pane.close"]);
});
