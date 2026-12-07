import { expect, test } from "bun:test";
import {
  buildScopePills,
  collectLayoutIndex,
  computeOverrides,
  diagnoseLayoutBindings,
  filterShortcuts,
  findChordConflicts,
  parseKeysConfig,
  patchKeysText,
  resetLayoutOverrides,
} from "../defaults/frame/settings/shortcuts.js";

const commands = new Set(["app.help", "tab.new", "terminal.search", "layout.hide", "layout.resize", "layout.select", "layout.show"]);
const hatch = "ctrl-alt-shift-escape";
const normalize = (keys: string) => {
  const normalized = new Map([["alias-a", "key-a"], ["other-a", "key-a"], ["alias-reset", hatch]]).get(keys) ?? keys;
  return { ok: Boolean(keys.trim()), normalized, label: keys === hatch ? "Native reset label" : keys, error: keys.trim() ? null : "Empty draft" };
};
const parse = (config: Record<string, Record<string, unknown>>, error: string | null = null) => parseKeysConfig(JSON.stringify(config), error, {
  commands,
  normalizeKeyChord: normalize,
  validateKeysText: () => ({ loadable: true, entries: Object.entries(config).flatMap(([section, bindings]) => (
    Object.entries(bindings).map(([keys, resolvedAction]) => ({ section, keys, resolvedAction, ...normalize(keys), error: null }))
  )) }),
});

test("joins opaque native entries to raw file keys and actions", () => {
  const rawAction = { command: "old.action", args: { title: "Notes" } };
  const resolvedAction = { ...rawAction, command: "tab.new" };
  const config = { global: { "key-a": rawAction }, "layout:idea": { "key-a": "layout.show:sidebar" } };
  const result = parseKeysConfig(JSON.stringify(config), null, {
    commands,
    normalizeKeyChord: normalize,
    validateKeysText: () => ({ loadable: true, entries: [
      { section: "layout:idea", keys: "key-a", normalized: "different-id", label: "Different label", resolvedAction: "layout.show:sidebar" },
      { section: "global", keys: "key-a", normalized: "opaque:id", label: "Native label", resolvedAction, error: "Native warning" },
    ] }),
  });
  expect(result.locked).toBe(false);
  expect(result.entries).toMatchObject([
    { scope: "global", normalized: "opaque:id", label: "Native label", rawAction, action: "tab.new", issue: { message: "Native warning" } },
    { scope: "layout:idea", normalized: "different-id", label: "Different label" },
    { locked: true, action: "app.reset", label: "Native reset label" },
  ]);
});

test("uses the same bridge for missing files and locks invalid or unreadable configs", () => {
  const calls: string[] = [];
  const bridge = {
    commands,
    normalizeKeyChord: normalize,
    validateKeysText: (text: string) => {
      calls.push(text);
      return { loadable: true, entries: [] };
    },
  };
  for (const text of [null, "{}"]) {
    expect(parseKeysConfig(text, null, bridge)).toMatchObject({ locked: false, entries: [{ locked: true, action: "app.reset" }] });
  }
  expect(calls).toEqual(["{}", "{}"]);
  expect(parseKeysConfig("{", null, bridge).error).toContain("invalid JSON");
  expect(parseKeysConfig("[]", null, bridge).error).toContain("root must be an object");
  expect(parseKeysConfig('{"global": []}', null, bridge).error).toContain("global must be an object");
  expect(parse({ global: { "key-a": "app.help" } }, " disk error\n")).toMatchObject({ locked: true, error: " disk error\n" });
  expect(parseKeysConfig("{}", null, { ...bridge, validateKeysText: undefined })).toMatchObject({ locked: true });
});

test("locks to the reserved entry and surfaces native parse rejection errors", () => {
  const error = "data did not match any variant of untagged enum Binding";
  const result = parseKeysConfig('{"global":{"ctrl-a":42}}', null, {
    commands,
    normalizeKeyChord: normalize,
    validateKeysText: () => ({ loadable: false, error, entries: [] }),
  });
  expect(result).toMatchObject({
    locked: true,
    error,
    entries: [{ scope: "global", keys: hatch, action: "app.reset", locked: true }],
  });
  expect(result.entries).toHaveLength(1);
});

test("locks when native validation omits a binding without an error", () => {
  for (const native of [
    { loadable: true, error: null, entries: [] },
    { loadable: true, entries: [] },
  ]) {
    const result = parseKeysConfig('{"global":{"ctrl-a":"app.help"}}', null, {
      commands,
      normalizeKeyChord: normalize,
      validateKeysText: () => native,
    });
    expect(result).toMatchObject({
      locked: true,
      error: "Shortcut validator omitted a binding",
      entries: [{ scope: "global", keys: hatch, action: "app.reset", locked: true }],
    });
    expect(result.entries).toHaveLength(1);
  }
});

test("locks with the native error when a non-loadable result has no entry errors", () => {
  const error = "Native key configuration is not loadable";
  const result = parseKeysConfig('{"global":{"ctrl-a":"app.help"}}', null, {
    commands,
    normalizeKeyChord: normalize,
    validateKeysText: () => ({ loadable: false, error, entries: [
      { section: "global", keys: "ctrl-a", resolvedAction: "app.help", ...normalize("ctrl-a") },
    ] }),
  });
  expect(result).toMatchObject({
    locked: true,
    error,
    entries: [{ scope: "global", keys: hatch, action: "app.reset", locked: true }],
  });
  expect(result.entries).toHaveLength(1);
});

test("compares native identities for overrides and same-scope conflicts", () => {
  const { entries } = parse({
    global: { "key-a": "app.help", "alias-a": "tab.new" },
    terminal: { "other-a": "terminal.search" },
    "layout:idea": { "alias-a": "terminal" },
    "mod:editor": { "key-a": "editor.save" },
  });
  expect(computeOverrides(entries, "idea")[0]).toMatchObject({
    overrideText: "Overridden by layout:idea",
    focusOverrideText: "Overridden in focus: terminal, mod:editor",
  });
  expect(computeOverrides(entries, "other")[0].overrideText).toBeUndefined();
  expect(findChordConflicts(entries, "global", "key-a", "alias-a").map(({ keys }) => keys)).toEqual(["key-a"]);
  expect(findChordConflicts(entries, "global", hatch)).toEqual([]);
});

test.each(["layout:idea", "terminal"])("does not let an invalid non-object binding in %s override global", (scope) => {
  const error = 'unknown action "not-a-command"';
  const config = { global: { "ctrl-a": "app.help" }, [scope]: { "ctrl-a": "not-a-command" } };
  const { entries, locked } = parseKeysConfig(JSON.stringify(config), null, {
    commands,
    normalizeKeyChord: normalize,
    validateKeysText: () => ({ loadable: false, error, entries: [
      { section: "global", keys: "ctrl-a", resolvedAction: "app.help", ...normalize("ctrl-a") },
      { section: scope, keys: "ctrl-a", resolvedAction: "not-a-command", ...normalize("ctrl-a"), error },
    ] }),
  });
  expect(locked).toBe(false);
  expect(entries[1]).toMatchObject({ scope, normalized: "ctrl-a", issue: { message: error } });
  const [global] = computeOverrides(entries, "idea");
  expect(global).toMatchObject({ scope: "global", action: "app.help" });
  expect(global.overrideText).toBeUndefined();
  expect(global.focusOverrideText).toBeUndefined();
});

test("filters by scope, issues, native labels and canonical query candidates", () => {
  const { entries } = parse({ global: { "key-a": "tab.new" }, terminal: { "key-b": "terminal.search" } });
  entries[0].label = "⌘A";
  entries[1].issue = { message: "Native diagnostic" };
  const queries: string[] = [];
  const search = (query: string) => {
    queries.push(query);
    return { normalized: query === "cmd-shift-w" || query === "shift-cmd-w" ? "key-a" : null };
  };
  for (const query of ["cmd+shift+w", "shift+cmd+w", "cmd shift w", "⌘A", "new tab", "tab new"]) {
    expect(filterShortcuts(entries, query, "All", search).map(({ action }) => action)).toEqual(["tab.new"]);
  }
  expect(queries).toContain("cmd-shift-w");
  expect(filterShortcuts(entries, "cmd+w", "All", search)).toEqual([]);
  expect(filterShortcuts(entries, "", "Issues", search).map(({ keys }) => keys)).toEqual(["key-b"]);
  expect(filterShortcuts(entries, "⌘A", "terminal", search)).toEqual([]);
  expect(buildScopePills(entries)).toEqual(["All", "global", "terminal", "Issues"]);
});

test("diagnoses short and object layout commands after applying overrides", () => {
  const tree = { type: "row", id: "root", children: [
    { type: "stack", id: "stack", children: [{ type: "column", id: "child", children: [{ type: "block", id: "grandchild" }] }] },
    { type: "column", id: "sidebar" },
  ] };
  expect(collectLayoutIndex(tree)).toMatchObject({ nodes: ["root", "stack", "child", "grandchild", "sidebar"], stacks: ["stack"] });
  const { entries } = parse({
    global: {
      "key-a": "layout.show:missing",
      "key-b": { command: "layout.select", args: { stack: "stack", child: "child" } },
      "key-c": { command: "layout.select", args: { stack: "stack", child: "grandchild" } },
      "key-d": "layout.resize:dynamic-pane",
      "key-e": "layout.select:stack",
      "key-f": { command: "layout.select", args: { stack: "sidebar", child: "child" } },
      "key-g": { command: "layout.show", args: { id: "missing-show" } },
    },
    "layout:idea": { "alias-a": "terminal" },
    "layout:other": { "key-h": "layout.hide:missing-other" },
  });
  const diagnostics = diagnoseLayoutBindings(computeOverrides(entries, "idea"), tree, "idea");
  expect(diagnostics.filter(({ issue }) => issue).map(({ issue }) => issue.message)).toEqual([
    'layout.select child "grandchild" is not a direct child of "stack"',
    'Layout node "dynamic-pane" is missing from the active layout. You can ignore this if the ID names a dynamic pane.',
    "layout.select needs a child ID; use an object binding with stack and child",
    'layout.select target "sidebar" is not a stack in this layout',
    'Layout node "missing-show" is missing from the active layout',
  ]);
});

test("patches raw bindings without altering unrelated keys, scopes, or actions", () => {
  const patch = (text: string | null, options: Parameters<typeof patchKeysText>[1]) => JSON.parse(patchKeysText(text, options, normalize));
  const source = '{"global":{"key-a":"old.action","alias-a":"tab.new","":"app.help"},"layout:idea":{"key-b":"tab.new"}}';
  expect(patch(null, { scope: "global", keys: "key-a", action: "app.help" })).toEqual({ global: { "key-a": "app.help" } });
  expect(patch(source, { scope: "global", oldKeys: "alias-a", keys: "key-b", action: "tab.new" })).toEqual({
    global: { "key-a": "old.action", "": "app.help", "key-b": "tab.new" }, "layout:idea": { "key-b": "tab.new" },
  });
  expect(patch('{"global":{"alias-a":"tab.new"}}', { scope: "global", keys: "other-a", remove: true })).toEqual({ global: {} });
  expect(patch('{"global":{"":"app.help"}}', { scope: "global", oldKeys: "", keys: "key-b", action: "app.help" })).toEqual({ global: { "key-b": "app.help" } });
  const reset = JSON.parse(resetLayoutOverrides(source, "idea"));
  expect(patch(source, { scope: "layout:idea", keys: "key-b", remove: true })).toEqual(reset);
  expect(() => patch(source, { scope: "global", keys: "", action: "app.help" })).toThrow("Empty draft");
});

test("protects the system binding while allowing removal of a raw conflicting alias", () => {
  expect(() => patchKeysText("{}", { scope: "global", keys: "alias-reset", action: "app.help" }, normalize)).toThrow("system escape hatch");
  const builtIn = JSON.stringify({ global: { [hatch]: "app.reset" } });
  expect(() => patchKeysText(builtIn, { scope: "global", keys: "alias-reset", remove: true }, normalize)).toThrow("system escape hatch");
  const alias = '{"global":{"alias-reset":"app.reset"}}';
  expect(JSON.parse(patchKeysText(alias, { scope: "global", keys: "alias-reset", remove: true }, normalize))).toEqual({ global: {} });
});
