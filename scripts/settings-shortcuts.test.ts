import { test, expect } from "bun:test";
import { readFile } from "node:fs/promises";
import {
  buildScopePills,
  collectLayoutIndex,
  computeOverrides,
  diagnoseLayoutBindings,
  filterShortcuts,
  formatShortcut,
  normalizeAction,
  normalizeKeyChord,
  parseKeysConfig,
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
    ["ctrl-j", undefined],
  ]);
  const overrides = computeOverrides(entries, "idea").filter((entry) => entry.scope === "global" && !entry.locked);
  expect(overrides.map(({ keys, overrideText }) => [keys, overrideText])).toEqual(
    Object.keys(global).map((key) => [key, undefined]),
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
});
