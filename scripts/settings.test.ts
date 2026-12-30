import { test, expect, mock } from "bun:test";

function fixtureChord(keys: string) {
  const fixtures = new Map([
    ["ctrl-alt-shift-escape", ["ctrl-alt-shift-escape", platform === "macos" ? "⌃⌥⇧Esc" : "Ctrl Alt ⇧ Esc"]],
    ["shift-ctrl-alt-escape", ["ctrl-alt-shift-escape", "Ctrl Alt ⇧ Esc"]],
    ["secondary-a", platform === "macos" ? ["platform-a", "⌘A"] : ["ctrl-a", "Ctrl A"]],
    ["secondary-b", platform === "macos" ? ["platform-b", "⌘B"] : ["ctrl-b", "Ctrl B"]],
    ["cmd-a", ["platform-a", "⌘A"]],
    ["cmd-b", ["platform-b", "⌘B"]],
    ["cmd-ctrl-a", ["ctrl-platform-a", "⌃⌘A"]],
    ["ctrl-cmd-a", ["ctrl-platform-a", "⌃⌘A"]],
  ]);
  if (!keys.trim()) return { ok: false, normalized: null, label: null, error: "key shortcut cannot be empty" };
  const [normalized, label] = fixtures.get(keys) ?? [keys, keys];
  return { ok: true, normalized, label, error: null };
}

// What a click in the Settings window writes to settings.json, without a window or a core.
// settings.json as the mod sees it through readTextFile / writeTextFile.
const disk: {
  raw: string | null;
  keysRaw: string | null;
  keysError: string | null;
  writes: number;
  fail?: string;
  readFail?: string;
  race?: string;
  beforeWrite?: () => Promise<void>;
  beforeKeysRead?: () => Promise<void>;
  toasts: any[];
} = { raw: null, keysRaw: '{"global":{"ctrl-a":"app.help"}}', keysError: null, writes: 0, toasts: [] };

function resetDisk(raw: string | null, { fail, readFail, race }: Pick<typeof disk, "fail" | "readFail" | "race"> = {}) {
  Object.assign(disk, { raw, keysRaw: '{"global":{"ctrl-a":"app.help"}}', keysError: null, writes: 0, fail, readFail, race, beforeWrite: undefined, beforeKeysRead: undefined, toasts: [] });
  shown.name = "example";
}

function delayNextWrite() {
  let signalStarted!: () => void;
  let release!: () => void;
  const started = new Promise<void>((resolve) => { signalStarted = resolve; });
  const released = new Promise<void>((resolve) => { release = resolve; });
  disk.beforeWrite = () => {
    disk.beforeWrite = undefined;
    signalStarted();
    return released;
  };
  return { started, release };
}
const shown = {
  name: "example",
  options: {
    zebra: { kind: "switch", label: "Zebra", default: false },
    apple: { kind: "switch", label: "Apple", default: true },
    mode: { kind: "choice", label: "Sidebar button", default: "rail", choices: [
      { value: "rail", label: "Rail" }, { value: "hide", label: "Hide" },
    ] },
  },
};
const element: any = new Proxy({}, {
  get: () => () => element,
});
type Rendered = {
  items: (Rendered | string)[];
  id?: string;
  click?: (event: unknown, cx: unknown) => void;
  mouseDownLeft?: (event: unknown, cx: unknown) => void;
};

function recordElement() {
  const node: Rendered = { items: [] };
  const proxy: any = new Proxy(node, {
    get(target, method) {
      if (method in target || method === "id" || method === "click" || method === "mouseDownLeft") {
        if (method === "id" && !target.id) return (id: string) => { target.id = id; return proxy; };
        return Reflect.get(target, method);
      }
      if (method === "child") return (item: Rendered | string) => { node.items.push(item); return proxy; };
      if (method === "children") return (items: Rendered[]) => { node.items.push(...items); return proxy; };
      if (method === "when") return (yes: boolean, build: (el: Rendered) => void) => { if (yes) build(proxy); return proxy; };
      if (method === "on_click") return (action: Rendered["click"]) => { node.click = action; return proxy; };
      if (method === "on_mouse_down") return (button: string, action: Rendered["mouseDownLeft"]) => {
        if (button === "left") node.mouseDownLeft = action;
        return proxy;
      };
      return () => proxy;
    },
  });
  return proxy;
}

function parentOf(node: Rendered | string, childId: string): Rendered | undefined {
  if (typeof node === "string") return undefined;
  for (const child of node.items) {
    if (typeof child !== "string" && child.id === childId) return node;
    const found = parentOf(child, childId);
    if (found) return found;
  }
  return undefined;
}

function* renderedItems(node: Rendered | string): Iterable<Rendered | string> {
  yield node;
  if (typeof node !== "string") for (const child of node.items) yield* renderedItems(child);
}

function control(tree: Rendered | string, id: string) {
  return Array.from(renderedItems(tree)).find((item): item is Rendered => typeof item !== "string" && item.id === id);
}

function activeLayout(tree: Rendered, name: string) {
  const tile = `st-l-${name}`;
  const section = tree.items.find((item) => control(item, tile));
  expect(section).toBeDefined();
  return section!;
}

let record = false;
let rendering = false;
let platform = "linux";
let herdEnabled = true;
const overlayChanges: unknown[][] = [];
let commandWaits = 0;
let section = "look";
let wslList: { code: number; stdout: string; stderr: string } | Error;
const runCommands: string[] = [];
const captureWaiters: Array<(value: string | null) => void> = [];
let captureCancels = 0;
let otherLayouts: Record<string, { title?: string; id?: string; type?: string; children?: unknown[] }> = {};
const makeElement = () => record ? recordElement() : element;
let unavailable: Record<string, unknown> = {};
let herdHc: ((args: string[]) => Promise<{ code: number; stdout: string; stderr: string }>) | undefined;
mock.module("gpui-kit", () => ({ View: class {}, div: makeElement, svg: makeElement, image: makeElement, PathBuilder: {} }));
mock.module("gpui-base", () => ({
  h_flex: makeElement, v_flex: makeElement, TextView: {}, Popup: { new: makeElement },
  Scrollbar: { new: makeElement, vertical: makeElement },
  ScrollHandle: { new: () => ({ release() {} }) },
  Input: { new: makeElement },
  InputState: { new: (options: { value?: string } = {}) => {
    if (rendering) throw new TypeError("refuse_creation_in_render");
    let value = options.value ?? "";
    let change: ((event: unknown, cx: unknown) => void) | undefined;
    let onFocus: ((event: unknown, cx: unknown) => void) | undefined;
    return {
      value: () => value,
      set_value: (text: string) => { value = text; },
      on: (event: string, handler: typeof change) => {
        if (event === "change") change = handler;
        if (event === "focus") onFocus = handler;
      },
      focus: (cx?: unknown) => { onFocus?.(null, cx ?? { notify() {} }); },
      type: (text: string, cx: unknown) => { value = text; change?.(null, cx); },
    };
  } },
}));
const values = {
  theme: () => ({ background: "#17191d", foreground: "#eeeeef", border: "#ffffff18", blocked: "#f0705f" }), themes: () => [], fonts: () => [], settings: () => ({ zoom: 1 }),
  telemetry: () => ({}), playSound: () => {}, props: () => ({ overlay: "settings", section }),
  closeOverlay: (id: string) => overlayChanges.push(["close", id]),
  openOverlay: (spec: unknown) => overlayChanges.push(["open", spec]),
  nextCommand: () => { commandWaits++; return new Promise(() => {}); },
  window: () => ({ platform }),
  updates: () => ({ app: {}, core: { version: "0.1.22" } }),
  hc: async (args: string[]) => herdHc ? herdHc(args) : ({ code: 0, stdout: '{"machines":[]}', stderr: "" }),
  exec: async () => {
    if (wslList instanceof Error) throw wslList;
    return wslList;
  },
  layout: () => otherLayouts[shown.name] ?? shown,
  layouts: () => ["example", ...Object.keys(otherLayouts)],
  run: (cmd: string, args: { name: string }) => {
    runCommands.push(cmd);
    if (cmd === "layout.switch") shown.name = args.name;
  },
  layoutOptions: () => ({}),
  unavailableLayoutOptions: () => unavailable,
  captureKeystroke: () => new Promise<string | null>((resolve) => {
    captureWaiters.push(resolve);
  }),
  cancelKeystrokeCapture: () => {
    captureCancels++;
    while (captureWaiters.length) captureWaiters.shift()?.(null);
  },
  defaultKeysText: () => '{"global":{"ctrl-a":"app.help"}}',
  normalizeKeyChord: fixtureChord,
  validateKeysText: (text: string) => {
    const root: Record<string, Record<string, unknown>> = JSON.parse(text);
    const entries = Object.entries(root).flatMap(([section, bindings]) => Object.entries(bindings).map(([keys, action]) => {
      const { normalized, label } = fixtureChord(keys);
      const reserved = normalized === "ctrl-alt-shift-escape";
      const malformedArgs = action && typeof action === "object" && "args" in action && action.args === null;
      const error = reserved ? "ctrl-alt-shift-escape is reserved for resetting Herdr"
        : malformedArgs ? "args must be an object" : null;
      return { section, keys, normalized, label, resolvedAction: action, error, reserved };
    }));
    const errors = entries.flatMap(({ error }) => error ? [error] : []);
    return { ok: errors.length === 0, loadable: !entries.some(({ reserved }) => reserved), error: errors.join("; ") || null, entries };
  },
  commands: () => [
    "app.help", "app.reset", "space.new", "tab.new", "terminal.search",
    "layout.toggle", "layout.show", "layout.hide", "layout.resize", "layout.select",
  ].map(name => ({ name })),
  shared: (key: string) => key === "herd.enabled" ? herdEnabled : shown.name,
  home: () => "/home", appHome: () => "/home", setShared: () => {},
  notify: (n: any) => { disk.toasts.push(n); },
  readTextFile: async (path: string) => {
    if (disk.readFail) throw new Error(disk.readFail);
    if (path === "/home/keys.json") {
      const text = disk.keysRaw;
      const beforeRead = disk.beforeKeysRead;
      disk.beforeKeysRead = undefined;
      await beforeRead?.();
      return text;
    }
    if (path === "/home/keys.error") return disk.keysError;
    return disk.raw;
  },
  writeTextFile: async (path: string, text: string, expected: string | null) => {
    disk.writes++;
    if (disk.beforeWrite) await disk.beforeWrite();
    if (disk.fail) throw new Error(disk.fail);
    if (disk.race !== undefined) {
      if (path === "/home/keys.json") disk.keysRaw = disk.race;
      else disk.raw = disk.race;
      disk.race = undefined;
    }
    const current = path === "/home/keys.json" ? disk.keysRaw : disk.raw;
    if (expected !== current) throw new Error("changed since read");
    if (path === "/home/keys.json") disk.keysRaw = text;
    else disk.raw = text;
  },
};
mock.module("herdr", () => values);
const { default: Settings } = await import("../defaults/frame/settings/main.js");
const { palette } = await import("../defaults/frame/settings/ui.js");
const { surfaces } = await import("../defaults/mods/machine-add/main.js");

function contrastRatio(a: string, b: string) {
  const luminance = (hex: string) => [0.2126, 0.7152, 0.0722].reduce((sum, weight, i) => {
    const offset = 1 + i * 2;
    const channel = parseInt(hex.slice(offset, offset + 2), 16) / 255;
    return sum + weight * (channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4);
  }, 0);
  const [dark, light] = [luminance(a), luminance(b)].sort((x, y) => x - y);
  return (light + 0.05) / (dark + 0.05);
}

const win98 = (await Bun.file(new URL("../defaults/themes/win98.json", import.meta.url)).json()).colors;
test.each([
  ["Graphite", { background: "#17191d", popover: "#25272b", foreground: "#eeeeef", muted: "#98999b", border: "#ffffff18", blocked: "#f0705f" }],
  ["Paper", { background: "#ffffff", popover: "#ffffff", foreground: "#1b1b1e", muted: "#69696b", border: "#00000017", blocked: "#c93c2c" }],
  ["Win98", win98],
])("%s keeps Settings and Add a machine readable", (name, theme) => {
  const settingsColors = palette(theme);
  const addColors = surfaces(theme);
  for (const colors of [settingsColors, addColors]) {
    for (const surface of [colors.canvas, colors.card]) {
      for (const text of [colors.foreground, colors.muted, colors.dim, colors.danger]) {
        expect(contrastRatio(text, surface)).toBeGreaterThanOrEqual(4.5);
      }
    }
  }
  expect(settingsColors).toMatchObject(addColors);
  if (name === "Win98") {
    expect(settingsColors.card).toBe(theme.popover);
    expect(settingsColors.canvas).not.toBe(settingsColors.card);
  }
});

function settled(invoke: (cx: unknown) => void) {
  return new Promise<void>((done) => {
    invoke({ spawn: (task: (cx: unknown) => Promise<void>) => task({ notify: done }) });
  });
}

async function change(raw: string | null, edit: (q: Record<string, any>) => void, fail?: string, readFail?: string) {
  resetDisk(raw, { fail, readFail });
  const view = new Settings();
  await settled((cx) => view.change(edit, cx));
  return { view, toasts: disk.toasts };
}

test("unavailable positions keep their row, explain why, and cannot be clicked", () => {
  record = true;
  unavailable = {
    zebra: { blocked: { off: ["usage"] }, active: "on" },
    mode: { blocked: { hide: ["panel"] }, active: "rail" },
  };
  try {
    const view = new Settings();
    const tree = view.layoutOptionRows({});
    const strings = [...renderedItems(tree)].filter((item) => typeof item === "string");
    expect(strings).toContain("Zebra");
    expect(strings).toContain("Requires mod: usage.");
    expect(strings).toContain("Requires mod: panel.");
    expect(control(tree, "st-opt-zebra-0")).toBeDefined();
    expect(control(tree, "st-opt-zebra-0")?.click).toBeUndefined();
    expect(control(tree, "st-opt-zebra-1")?.click).toBeFunction();
    expect(control(tree, "st-opt-mode-0")?.click).toBeFunction();
    expect(control(tree, "st-opt-mode-1")?.click).toBeUndefined();
  } finally {
    record = false;
    unavailable = {};
  }
});

test("a change writes settings.json, keeping what else it holds", async () => {
  const { view, toasts } = await change('{"font_size": 15}', (q) => { q.wsl = "Ubuntu"; });
  expect(JSON.parse(disk.raw!)).toEqual({ font_size: 15, wsl: "Ubuntu" });
  expect(view.person).toEqual({ font_size: 15, wsl: "Ubuntu" });
  expect(toasts).toEqual([]);
});

test("Alerts shows Notch island only on macOS and toggles the default setting", async () => {
  record = true;
  const view = new Settings();
  try {
    for (const nonMacPlatform of ["linux", "windows"] as const) {
      platform = nonMacPlatform;
      view.person = {};
      expect(control(view.alerts({}), "st-notch-island")).toBeUndefined();
    }

    platform = "macos";
    resetDisk('{"font_size":15,"dock_badge":false}');
    view.person = { dock_badge: false };
    let tree = view.alerts({});
    const dock = control(tree, "st-dock-badge");
    const island = control(tree, "st-notch-island");
    expect(dock).toBeDefined();
    expect(island).toBeDefined();
    const ids = Array.from(renderedItems(tree)).flatMap((item) => typeof item === "string" ? [] : item.id ? [item.id] : []);
    expect(ids.indexOf("st-notch-island")).toBeGreaterThan(ids.indexOf("st-dock-badge"));

    await settled((context) => island!.click!(null, context));
    expect(JSON.parse(disk.raw!)).toEqual({ font_size: 15, dock_badge: false, notch_island: false });
    tree = view.alerts({});
    await settled((context) => control(tree, "st-notch-island")!.click!(null, context));
    expect(JSON.parse(disk.raw!)).toEqual({ font_size: 15, dock_badge: false });
  } finally {
    record = false;
    platform = "linux";
  }
});

test("Alerts shows test notification progress, inline error, and success from nextCommand", async () => {
  const waiters: Array<(command: string) => void> = [];
  const dispatched: string[] = [];
  record = true;
  section = "alerts";
  mock.module("herdr", () => ({
    ...values,
    nextCommand: () => {
      commandWaits++;
      return new Promise<string>((resolve) => { waiters.push(resolve); });
    },
    run: (cmd: string) => { dispatched.push(cmd); },
  }));
  const view = new Settings();
  const cx = {
    focus_handle: () => ({ focus() {} }),
    spawn: (task: (context: unknown) => Promise<void>) => { void task(cx); },
    notify: () => {},
  };
  try {
    view.init({}, cx);
    const send = control(view.alerts({}), "st-test-notification");
    expect(send).toBeDefined();
    send!.click!(null, cx);
    expect(dispatched).toEqual(["app.test_notification"]);
    expect([...renderedItems(view.alerts({}))]).toContain("Sending test notification...");

    waiters.shift()!("test-notification:error:system notification authorization denied");
    await Promise.resolve();
    await Promise.resolve();
    expect([...renderedItems(view.alerts({}))]).toContain("system notification authorization denied");

    waiters.shift()!("test-notification:ok");
    await Promise.resolve();
    await Promise.resolve();
    const afterOk = [...renderedItems(view.alerts({}))];
    expect(afterOk).toContain("Test notification sent.");
    expect(afterOk).not.toContain("system notification authorization denied");
  } finally {
    record = false;
    section = "look";
    mock.module("herdr", () => values);
  }
});

type Choice = (value: string, cx: unknown) => void;

function captureChoice(view: InstanceType<typeof Settings>, render: () => void) {
  let choose!: Choice;
  view.layoutOptionPicker = (_t: unknown, _id: string, _options: unknown, _selected: unknown, action: Choice) => {
    choose = action;
    return element;
  };
  render();
  return (value: string) => settled((cx) => choose(value, cx));
}

async function clickFirstOption(raw: string, race?: string, clicks = 1) {
  resetDisk(raw, { race });
  const view = new Settings();
  const labels: string[] = [];
  const actions: ((event: unknown, cx: unknown) => void)[] = [];
  view.row = (_t: unknown, label: string) => { labels.push(label); return element; };
  view.toggle = (_t: unknown, _id: string, _on: boolean, action: (event: unknown, cx: unknown) => void) => {
    actions.push(action);
    return element;
  };
  captureChoice(view, () => view.layoutOptionRows({}));
  expect(labels).toEqual(["Zebra", "Apple", "Sidebar button"]);
  await Promise.all(Array.from({ length: clicks }, () => settled((cx) => actions[0](null, cx))));
  return view;
}

function layoutChoice(view: InstanceType<typeof Settings>) {
  view.row = () => element;
  view.toggle = () => element;
  return captureChoice(view, () => view.layoutOptionRows({}));
}

test("the Layout card follows a pick and brings its options with it", () => {
  resetDisk(null);
  otherLayouts = Object.fromEntries(Array.from({ length: 11 }, (_, i) => [
    `other-${i}`, { title: `Other ${i}` },
  ]));
  record = true;
  try {
    const view = new Settings();
    view.previews = {};
    view.layoutTitles = Object.fromEntries(Object.entries(otherLayouts).map(([name, { title }]) => [name, title]));
    const cx = { spawn() {}, notify() {} };
    const first = view.layoutPicker({}, cx);
    const firstActive = activeLayout(first, "example");
    expect(Array.from(renderedItems(firstActive))).toContain("Zebra");
    expect(control(firstActive, "st-opt-zebra")).toBeDefined();
    expect(control(firstActive, "st-l-other-0")).toBeUndefined();
    expect(Array.from(renderedItems(first))).toContain("11");
    const next = control(first, "st-l-other-0");
    expect(next).toBeDefined();
    next!.click!(null, cx);

    const second = view.layoutPicker({}, cx);
    const active = activeLayout(second, "other-0");
    expect(Array.from(renderedItems(active))).toContain("Other 0");
    expect(Array.from(renderedItems(active))).toContain("This layout has no options.");
    expect(control(second, "st-opt-zebra")).toBeUndefined();
    expect(control(active, "st-l-example")).toBeUndefined();
    expect(Array.from(renderedItems(second))).toContain("11");

    otherLayouts = { "other-0": otherLayouts["other-0"], "other-1": otherLayouts["other-1"] };
    const third = Array.from(renderedItems(view.layoutPicker({}, cx)));
    expect(third).toContain("2");
  } finally {
    record = false;
    otherLayouts = {};
  }
});

test("an option click can save when settings.json is empty", async () => {
  resetDisk("");
  await layoutChoice(new Settings())("hide");
  expect(JSON.parse(disk.raw!)).toEqual({ layouts: { example: { mode: "hide" } } });
  expect(disk.toasts).toEqual([]);
});

test("overlapping clicks keep the layout each control was rendered for", async () => {
  resetDisk('{"layouts":{"example":{"mode":"rail"},"other":{"mode":"hide"}},"keep":1}');
  const view = new Settings();
  const example = layoutChoice(view);
  const write = delayNextWrite();
  const pending = example("hide");
  await write.started;
  shown.name = "other";
  const other = layoutChoice(view);
  const second = other("rail");
  write.release();
  await Promise.all([pending, second]);
  expect(JSON.parse(disk.raw!)).toEqual({ layouts: { example: { mode: "hide" }, other: { mode: "rail" } }, keep: 1 });
  expect(disk.toasts).toEqual([]);
});

test("an option click retries a conflict and preserves unrelated choices", async () => {
  const raw = '{"layouts":{"example":{"retired":"keep"},"other":{"mode":"full"}},"outside":1}';
  const raced = '{"layouts":{"example":{"retired":"keep"},"other":{"mode":"full"}},"outside":2}';
  await clickFirstOption(raw, raced);
  expect(disk.writes).toBe(2);
  expect(JSON.parse(disk.raw!)).toEqual({
    layouts: { example: { retired: "keep", zebra: true }, other: { mode: "full" } },
    outside: 2,
  });
  expect(disk.toasts).toEqual([]);
});

test("two switch clicks before reload flip the latest saved value twice", async () => {
  await clickFirstOption('{"layouts":{"example":{"zebra":"retired","keep":1}}}', undefined, 2);
  expect(JSON.parse(disk.raw!)).toEqual({ layouts: { example: { zebra: false, keep: 1 } } });
  expect(disk.writes).toBeGreaterThanOrEqual(2);
  expect(disk.toasts).toEqual([]);
});

test("an option click leaves malformed settings maps alone", async () => {
  for (const raw of ['{"layouts":[]}', '{"layouts":{"example":[]}}']) {
    const view = await clickFirstOption(raw);
    expect(disk.raw).toBe(raw);
    expect(disk.writes).toBe(0);
    expect(view.settingsErrors["layout:example:zebra"]).toContain("must be an object");
  }
});

test("a broken settings.json is never written over, and says so", async () => {
  for (const raw of ['{"font_size": 15, "theme": "x",}', "null", "[]", "42", "{broken"]) {
    const { toasts } = await change(raw, (q) => { q.wsl = "Ubuntu"; });
    expect(disk.writes).toBe(0);
    expect(toasts).toEqual([{ title: "settings.json has errors: fix it first", level: "error" }]);
  }
});

test("a write that keeps failing is reported, not dropped", async () => {
  const { view, toasts } = await change("{}", (q) => { q.wsl = "Ubuntu"; }, "disk full");
  expect(disk.writes).toBe(3);
  expect(toasts).toEqual([{ title: "Not saved to settings.json", body: "disk full", level: "error" }]);
  expect(view.person?.wsl).toBeUndefined();
});

test("a settings.json that can't be read, or an edit that throws, says why", async () => {
  const unread = await change("{}", (q) => { q.wsl = "Ubuntu"; }, undefined, "permission denied");
  expect(disk.writes).toBe(0);
  expect(unread.toasts).toEqual([{ title: "Cannot read settings.json", body: "permission denied", level: "error" }]);

  const thrown = await change("{}", () => { throw new Error("no such section"); });
  expect(disk.writes).toBe(0);
  expect(thrown.toasts).toEqual([{ title: "Cannot read settings.json", body: "no such section", level: "error" }]);
});

test("Settings surfaces distro list failures and recovers without losing the selected distro", async () => {
  const view = new Settings();
  view.person = { wsl: "Ubuntu" };
  view.wslDistros = [];
  platform = "windows";
  try {
    wslList = new Error("wsl.exe unavailable");
    await view.loadWsl();
    expect(view.wslListError).toContain("Couldn't list WSL distros: Error: wsl.exe unavailable");
    expect(view.person.wsl).toBe("Ubuntu");
    wslList = { code: 1, stdout: "", stderr: "WSL is starting" };
    await view.loadWsl();
    expect(view.wslListError).toContain("WSL is starting");
    wslList = { code: 0, stdout: "Ubuntu\r\n日本語\r\nubuntu\r\ndocker-desktop\r\n", stderr: "" };
    await view.loadWsl();
    expect(view.wslListError).toBeNull();
    expect(view.wslDistros).toEqual(["Ubuntu", "日本語"]);
  } finally {
    platform = "linux";
  }
});

test("Settings WSL Restart runs app.restart without requesting an update", () => {
  const view = new Settings();
  view.person = { wsl: "Ubuntu" };
  view.wslDistros = ["Ubuntu"];
  view.machineList = [];
  runCommands.length = 0;
  record = true;
  platform = "windows";
  try {
    const restart = control(view.machines({}), "st-wsl-restart");
    expect(restart?.click).toBeFunction();
    restart!.click!(null, {});
    expect(runCommands).toEqual(["app.restart"]);
  } finally {
    record = false;
    platform = "linux";
  }
});

test("Settings saves the chosen distro at once and keeps what else settings.json holds", async () => {
  resetDisk('{"font":"Geist","core":"/home/Name With Space/hc"}');
  const view = new Settings();
  view.handle = { focus() {} };
  await view.load();
  await settled((cx) => view.selectWsl("Ubuntu", cx));
  const expected = { font: "Geist", core: "/home/Name With Space/hc", wsl: "Ubuntu" };
  expect(view.person).toEqual(expected);
  expect(JSON.parse(disk.raw!)).toEqual(expected);
});

test("Settings saves Windows as no distro", async () => {
  resetDisk('{"font":"Geist","wsl":"Ubuntu"}');
  const view = new Settings();
  view.handle = { focus() {} };
  await view.load();
  await settled((cx) => view.selectWsl(null, cx));
  expect(view.person).toEqual({ font: "Geist" });
  expect(JSON.parse(disk.raw!)).toEqual({ font: "Geist" });
});

test("Your herd keeps the paused cloud link and gates setup and invites by core state", () => {
  const view = new Settings();
  const t = { dim: "#aaa", working: "#aa0", border: "#333", background: "#111" };
  record = true;
  try {
    view.herd = { joined: true, admin: true, relay_state: "cut", sync_state: "connected" };
    let tree = view.herdStatus(t);
    expect(Array.from(renderedItems(tree))).toContain("Relay access paused");
    expect(control(tree, "st-herd-cloud")?.click).toBeDefined();
    expect(control(view.machineHeaderAction(t), "st-herd-invite")?.click).toBeDefined();

    view.herd = { joined: true, admin: false, mode: "hosted", sync_state: "connected" };
    tree = view.herdStatus(t);
    expect(control(view.machineHeaderAction(t), "st-herd-invite")?.click).toBeDefined();
    expect(Array.from(renderedItems(tree))).toContain("Limited access · only herd admins can invite devices and manage access.");

    view.herd.admin = true;
    expect(control(view.machineHeaderAction(t), "st-herd-invite")?.click).toBeDefined();
    view.herd = { joined: false };
    expect(control(view.machineHeaderAction(t), "st-herd-setup")?.click).toBeDefined();
  } finally { record = false; }
});

test("limited and last-admin devices cannot change the admin toggle", () => {
  const view = new Settings();
  const desktop = { key: "desktop", name: "Desktop", inbound: "everyone", outbound: "everyone", admin: true };
  const phone = { key: "phone", name: "Phone", inbound: "nobody", outbound: "desktop", expires_at: 4_000_000_000, admin: false };
  const t = { muted: "#ccc", blocked: "#f00", border: "#333", background: "#111" };
  view.herd = { admin: true, members: [desktop, phone] };
  record = true;
  try {
    const limited = view.deviceDetail(t, phone);
    expect(control(limited, "st-device-admin")?.click).toBeUndefined();
    expect(control(limited, "st-device-scope-desktop")?.click).toBeDefined();
    expect(control(limited, "st-device-extend")?.click).toBeDefined();
    expect(control(view.deviceDetail(t, desktop), "st-device-admin")?.click).toBeUndefined();

    phone.outbound = "everyone";
    phone.expires_at = 0;
    const calls: string[][] = [];
    view.herdAction = (args: string[]) => calls.push(args);
    control(view.deviceDetail(t, phone), "st-device-admin")?.click?.(null, null);
    expect(calls).toEqual([["machine", "access", "phone", "--admin", "on"]]);

    view.herd.admin = false;
    const readOnly = view.deviceDetail(t, phone);
    expect(control(readOnly, "st-device-admin")?.click).toBeUndefined();
    expect(control(readOnly, "st-herd-danger")).toBeUndefined();
  } finally { record = false; }
});

test("Your herd keeps SSH add available when it cannot offer setup or invites", () => {
  const view = new Settings();
  view.person = {};
  view.machineList = [];
  const tabs: string[] = [];
  view.openMachineAdd = (tab: string) => tabs.push(tab);
  const t = { working: "#aa0", border: "#333", background: "#111" };
  record = true;
  try {
    for (const status of [
      undefined,
      { error: { kind: "usage" } },
      { joined: true, admin: false, sync_state: "connected" },
      { joined: true, admin: true, sync_state: "offline" },
      { joined: true, admin: true, sync_state: "connected", relay_state: "cut" },
      { joined: true, admin: true, sync_state: "removed" },
      { joined: true, admin: true, sync_state: "connected", equivocated: true },
    ]) {
      view.herd = status;
      const tree = view.machines(t);
      expect(control(tree, "st-herd-setup")).toBeUndefined();
      expect(control(tree, "st-m-add-ssh")).toBeUndefined();
      const headerBtn = view.machineHeaderAction(t);
      expect(headerBtn).toBeDefined();
      headerBtn!.click!(null, {});
    }
    expect(tabs).toEqual(Array(7).fill("ssh"));

    for (const status of [{ joined: false }, { joined: true, admin: true, sync_state: "connected" }]) {
      view.herd = status;
      expect(control(view.machines(t), "st-m-add-ssh")).toBeUndefined();
    }
  } finally { record = false; }
});

test("legacy SSH remove stays compatible and switching requires a confirmed herd member", async () => {
  const view = new Settings();
  const t = { muted: "#ccc", accent: "#abc", border: "#333", background: "#111" };
  const machine = { name: "lab", target: "user@lab", state: "connected", shadows_network: "lab-peer" };
  const member = { name: "lab-peer", key: "peer" };
  view.machineBusy = {};
  view.machineResults = {};
  view.handle = { focus() {} };
  view.loadMachines = async () => {};
  let task: Promise<void> | undefined;
  const cx = { notify() {}, spawn(run: (cx: any) => Promise<void>) { task = run(cx); } };
  const calls: string[][] = [];
  herdHc = async (args) => { calls.push(args); return { code: 0, stdout: "{}", stderr: "" }; };
  record = true;
  try {
    view.herd = { joined: false };
    expect(control(view.machineRow(t, machine), "st-switch-lab")).toBeUndefined();
    view.machineAction("lab", "rm", cx);
    await task;
    expect(calls).toEqual([["machine", "rm", "lab"]]);

    view.herd = { admin: true, joined: true, members: [member] };
    const shadowed = view.machineRow(t, machine);
    expect(control(shadowed, "st-m-rm-lab")).toBeUndefined();
    control(shadowed, "st-switch-lab")?.click?.(null, cx);
    await task;
    expect(calls.at(-1)).toEqual(["--json", "machine", "rm", "--ssh", "lab"]);
  } finally { record = false; herdHc = undefined; }
});

test("Escape dismisses the picker, confirm strip, and device page before closing Settings", () => {
  const view = new Settings();
  const cx = { notify() {} };
  view.handle = { focus() {} };
  view.stack = [{ key: "desktop", name: "Desktop" }];
  view.picking = "wsl";
  view.herdConfirm = "danger:machine:rm:desktop";
  overlayChanges.length = 0;

  view.dismiss(cx);
  expect(view.picking).toBeNull();
  expect(view.herdConfirm).toBeTruthy();
  expect(view.stack).toHaveLength(1);
  view.dismiss(cx);
  expect(view.herdConfirm).toBeNull();
  expect(view.stack).toHaveLength(1);
  view.dismiss(cx);
  expect(view.stack).toHaveLength(0);
  expect(overlayChanges).toEqual([]);
  view.dismiss(cx);
  expect(overlayChanges).toEqual([["close", "settings"]]);
});

test("leaving the herd requires a separate confirmation control", () => {
  const view = new Settings();
  const cx = { notify() {} };
  const actions: string[][] = [];
  const args = ["network", "leave"];
  view.herdAction = (args: string[]) => actions.push(args);
  const render = () => view.herdDanger({ blocked: "#f00" }, "Leave this herd", "Requires a new invite.", args);
  record = true;
  try {
    const first = render();
    expect(control(first, "st-herd-confirm-confirm")).toBeUndefined();
    const trigger = control(first, "st-herd-danger")!.click!;
    trigger(null, cx);
    trigger(null, cx);
    const armed = render();
    expect(control(armed, "st-herd-danger")).toBeUndefined();
    expect(actions).toEqual([]);
    const confirm = control(armed, "st-herd-confirm-confirm")!.click!;
    control(armed, "st-herd-confirm-cancel")!.click!(null, cx);
    confirm(null, cx);
    expect(actions).toEqual([]);
    trigger(null, cx);
    control(render(), "st-herd-confirm-confirm")!.click!(null, cx);
    expect(actions).toEqual([args]);
  } finally { record = false; }
});

test("broken settings.json shows a warning with the current section", async () => {
  const view = new Settings();
  const previous = globalThis.window;
  Object.assign(globalThis, { window: { viewport_size: () => ({ width: 1280, height: 820 }) } });
  view.stack = [];
  view.section = "alerts";
  view.handle = { focus() {} };
  const cx = { notify() {} };
  record = true;
  try {
    resetDisk("{broken");
    await view.load();
    expect([...renderedItems(view.render(cx))]).toContain("settings.json has errors. Check settings.error before making changes.");
    resetDisk('{"sounds":{"enabled":false}}');
    await view.load();
    expect([...renderedItems(view.render(cx))]).not.toContain("settings.json has errors. Check settings.error before making changes.");
  } finally {
    record = false;
    Object.assign(globalThis, { window: previous });
  }
});

test("Add a machine closes Settings before opening the settings hand-off", () => {
  const view = new Settings();
  const previous = globalThis.window;
  Object.assign(globalThis, { window: { viewport_size: () => ({ width: 1280, height: 820 }) } });
  overlayChanges.length = 0;
  try {
    view.openMachineAdd("invite", { name: "lab" });
    expect(overlayChanges).toEqual([
      ["close", "settings"],
      ["open", expect.objectContaining({
        mod: "machine-add", kind: "dialog",
        props: { from: "settings", tab: "invite", herdSsh: { name: "lab" } },
      })],
    ]);
  } finally { Object.assign(globalThis, { window: previous }); }
});

function keyboardHarness(overrides?: Record<string, unknown>) {
  record = true;
  section = "keyboard";
  if (overrides) mock.module("herdr", () => ({ ...values, ...overrides }));
  const view = new Settings();
  const tasks: Promise<void>[] = [];
  let redraws = 0;
  const cx = {
    focus_handle: () => ({ focus() {} }),
    spawn: (task: (context: unknown) => Promise<void>) => { const before = commandWaits; const job = task(cx); if (before === commandWaits) tasks.push(job); },
    notify: () => { redraws++; },
    timer: { every() {} },
  };
  const settleTasks = () => Promise.all(tasks.splice(0));
  const tree = () => { rendering = true; try { return view.keyboard({}); } finally { rendering = false; } };
  const text = () => [...renderedItems(tree())].filter((item) => typeof item === "string");
  const cleanup = () => { record = false; section = "look"; if (overrides) mock.module("herdr", () => values); };
  view.init({}, cx);
  return { view, cx, tree, text, settleTasks, cleanup, redraws: () => redraws };
}

test("Keyboard loads and reloads shortcuts, searches live, and never writes", async () => {
  resetDisk('{"font_size":15}');
  disk.keysRaw = '{"global":{"ctrl-a":"app.help","ctrl-b":"layout.show:sidebar"}}';
  const { view, cx, tree, text, settleTasks, cleanup, redraws } = keyboardHarness();
  try {
    await settleTasks();
    expect(view.section).toBe("keyboard");
    expect(text()).toContain("app.help");
    expect(control(tree(), "st-keys-search")).toBeDefined();

    const beforeSearch = redraws();
    view.shortcutInput.type("app.help", cx);
    expect(redraws()).toBeGreaterThan(beforeSearch);
    expect(text()).toContain("app.help");
    expect(text()).not.toContain("app.reset");
    control(tree(), "st-keys-scope-terminal")!.click!(null, cx);
    expect(text()).toContain("No shortcuts match.");
    control(tree(), "st-keys-scope-all")!.click!(null, cx);
    view.shortcutInput.type("", cx);

    control(tree(), "st-keys-show-issues")!.click!(null, cx);
    expect(text()).toContain('Issue · Layout node "sidebar" is missing from the active layout');
    expect(text()).not.toContain("app.help");
    otherLayouts.withSidebar = { id: "sidebar", type: "block" };
    shown.name = "withSidebar";
    expect(control(tree(), "st-keys-issues-banner")).toBeUndefined();
    expect(text()).toContain("app.help");

    view.selectSection("look", cx);
    disk.keysRaw = '{"global":{"ctrl-b":"tab.new"}}';
    disk.keysError = "The loader rejected a binding";
    view.selectSection("keyboard", cx);
    await settleTasks();
    expect(control(tree(), "st-keys-error")).toBeDefined();
    expect(text()).toContain(disk.keysError);
    expect(text()).toContain("tab.new");
    expect(text()).not.toContain("app.help");

    disk.keysRaw = '{"global":{"ctrl-c":"app.help"}}';
    disk.keysError = null;
    expect(view.section).toBe("keyboard");
    view.selectSection("keyboard", cx);
    await settleTasks();
    expect(control(tree(), "st-keys-error")).toBeUndefined();
    expect(text()).toContain("app.help");
    expect(text()).not.toContain("tab.new");

    view.selectSection("look", cx);
    disk.keysRaw = "{";
    disk.keysError = null;
    view.selectSection("keyboard", cx);
    await settleTasks();
    expect(view.shortcutConfig.locked).toBe(true);
    expect(control(tree(), "st-keys-error")).toBeDefined();
    expect(text()).toContain("app.reset");
    expect(text()).not.toContain("tab.new");
    expect(disk.writes).toBe(0);
  } finally {
    delete otherLayouts.withSidebar;
    shown.name = "example";
    cleanup();
  }
});

test("Keyboard shows useful action details without duplicating bare commands", async () => {
  resetDisk(null);
  disk.keysRaw = JSON.stringify({ global: {
    "ctrl-a": "tab.new",
    "ctrl-b": "space.new:notes",
    "ctrl-c": { command: "layout.resize", args: { id: "sidebar", px: 240 } },
    "ctrl-d": "send:fixture text",
    "ctrl-e": "terminal",
    "ctrl-f": { command: "app.help" },
  } });
  const { text, settleTasks, cleanup } = keyboardHarness();
  try {
    await settleTasks();
    const rendered = text();
    expect(rendered).toContain("tab.new");
    expect(rendered).toContain("app.help");
    expect(rendered).not.toContain("tab new");
    expect(rendered).not.toContain("app help");
    for (const detail of ["space new notes", 'layout resize {"id":"sidebar","px":240}',
      'type "fixture text"', "let the terminal handle the key", "reset Herdr"]) {
      expect(rendered).toContain(detail);
    }
    expect(disk.writes).toBe(0);
  } finally {
    cleanup();
  }
});

test("Keyboard locks its list when reading keys.json fails", async () => {
  resetDisk(null);
  const { view, cx, tree, text, settleTasks, cleanup } = keyboardHarness();
  try {
    await settleTasks();
    expect(text()).toContain("app.help");
    disk.readFail = "permission denied";
    view.refreshShortcuts(cx);
    await settleTasks();
    const error = control(tree(), "st-keys-error");
    expect(error).toBeDefined();
    expect([...renderedItems(error!)]).toContain("Could not read keys.json: permission denied");
    expect(text()).toContain("app.reset");
    expect(text()).not.toContain("app.help");
    expect(disk.writes).toBe(0);
  } finally {
    cleanup();
  }
});

test("Keyboard discards an older refresh that finishes after a newer one", async () => {
  resetDisk(null);
  const { view, cx, tree, text, settleTasks, cleanup, redraws } = keyboardHarness();
  let finishOldRead: (() => void) | undefined;
  let older: Promise<void[]> | undefined;
  try {
    await settleTasks();
    disk.keysRaw = '{"global":{"ctrl-a":"space.new:stale"}}';
    disk.keysError = "Old loader error";
    disk.beforeKeysRead = () => new Promise<void>((resolve) => { finishOldRead = resolve; });
    view.refreshShortcuts(cx);
    older = settleTasks();
    expect(finishOldRead).toBeDefined();

    disk.keysRaw = '{"global":{"ctrl-b":"tab.new"}}';
    disk.keysError = null;
    view.refreshShortcuts(cx);
    await settleTasks();
    expect(text()).toContain("tab.new");
    expect(control(tree(), "st-keys-error")).toBeUndefined();

    const beforeStale = redraws();
    finishOldRead!();
    await older;
    expect(redraws()).toBe(beforeStale);
    expect(text()).toContain("tab.new");
    expect(text()).not.toContain("space.new");
    expect(control(tree(), "st-keys-error")).toBeUndefined();
    expect(disk.writes).toBe(0);
  } finally {
    finishOldRead?.();
    await older;
    cleanup();
  }
}, 2000);

test("Keyboard shows layout and terminal overrides and suppresses the shadowed layout issue", async () => {
  resetDisk(null);
  disk.keysRaw = JSON.stringify({
    global: { "ctrl-a": "layout.show:absent", "ctrl-b": "tab.new" },
    "layout:example": { "secondary-a": "terminal" },
    terminal: { "ctrl-b": "app.help" },
  });
  shown.name = "another";
  const { tree, text, settleTasks, cleanup } = keyboardHarness();
  try {
    await settleTasks();
    expect(control(tree(), "st-keys-issues-banner")).toBeDefined();
    expect(text()).toContain('Issue · Layout node "absent" is missing from the active layout');

    shown.name = "example";
    const rendered = text();
    expect(control(tree(), "st-keys-issues-banner")).toBeUndefined();
    expect(rendered).toContain("Overridden by layout:example");
    expect(rendered).toContain("Overridden in focus: terminal");
    expect(disk.writes).toBe(0);
  } finally {
    shown.name = "example";
    cleanup();
  }
});

test("Keyboard edits shortcuts, protects conflicts, and resets only the requested scope", async () => {
  resetDisk(null);
  disk.keysRaw = JSON.stringify({
    global: { "ctrl-a": "app.help", "ctrl-b": "tab.new" },
    "layout:example": { "ctrl-c": "terminal" },
  });
  const { view, cx, tree, settleTasks, cleanup } = keyboardHarness();
  try {
    await settleTasks();
    expect(control(tree(), "st-keys-reset-layout")).toBeDefined();
    const first = view.shortcutConfig.entries.find((entry: any) => entry.scope === "global" && entry.keys === "ctrl-a");
    expect(first).toBeDefined();
    const reserved = view.shortcutConfig.entries.find((entry: any) => entry.keys === "ctrl-alt-shift-escape");
    view.removeShortcut(reserved, cx);
    expect(disk.writes).toBe(0);

    view.saveShortcut(first, "ctrl-c", "app.help", cx);
    await settleTasks();
    await settleTasks();
    expect(JSON.parse(disk.keysRaw!)).toEqual({
      global: { "ctrl-b": "tab.new", "ctrl-c": "app.help" },
      "layout:example": { "ctrl-c": "terminal" },
    });

    const next = view.shortcutConfig.entries.find((entry: any) => entry.scope === "global" && entry.keys === "ctrl-c");
    view.saveShortcut(next, "ctrl-b", "app.help", cx);
    expect(view.shortcutConflict?.conflicts.map((entry: any) => entry.keys)).toEqual(["ctrl-b"]);
    expect(disk.writes).toBe(1);
    control(tree(), "st-keys-conflict-cancel")!.click!(null, cx);
    expect(view.shortcutConflict).toBeNull();

    view.saveShortcut(next, "ctrl-b", "app.help", cx);
    control(tree(), "st-keys-conflict-replace")!.click!(null, cx);
    await settleTasks();
    await settleTasks();
    expect(JSON.parse(disk.keysRaw!)).toEqual({
      global: { "ctrl-b": "app.help" },
      "layout:example": { "ctrl-c": "terminal" },
    });

    view.resetLayoutShortcuts("example", cx);
    await settleTasks();
    await settleTasks();
    expect(JSON.parse(disk.keysRaw!)).toEqual({ global: { "ctrl-b": "app.help" } });
  } finally {
    cleanup();
  }
});

test("Keyboard edits create inputs outside render and reject empty Apply without writing", async () => {
  resetDisk(null);
  disk.keysRaw = JSON.stringify({ global: { "ctrl-a": "app.help", "ctrl-b": "tab.new" } });
  const { view, cx, tree, settleTasks, cleanup } = keyboardHarness();
  try {
    await settleTasks();
    control(tree(), "st-keys-add")!.click!(null, cx);
    expect(view.shortcutEdits["new:"]).toBeDefined();
    const before = disk.writes;
    control(tree(), "st-keys-save-edit")!.click!(null, cx);
    expect(disk.writes).toBe(before);
    expect(disk.toasts.at(-1).body).toContain("key shortcut cannot be empty");
    view.shortcutEdits["new:"].keysInput.type("ctrl-z", cx);
    control(tree(), "st-keys-cancel-edit")!.click!(null, cx);
    expect(view.shortcutEdits["new:"]).toBeUndefined();

    const entry = view.shortcutConfig.entries.find((item: any) => item.scope === "global" && item.keys === "ctrl-a");
    control(tree(), "st-keys-edit-global-ctrl-a")!.click!(null, cx);
    view.shortcutConflict = { entry, keys: "ctrl-b", action: "app.help", conflicts: [view.shortcutConfig.entries.find((item: any) => item.keys === "ctrl-b")] };
    view.shortcutEdits["global:ctrl-a"].keysInput.type("ctrl-z", cx);
    expect(view.shortcutConflict).toBeNull();
    view.shortcutConflict = { entry, keys: "ctrl-b", action: "app.help", conflicts: [view.shortcutConfig.entries.find((item: any) => item.keys === "ctrl-b")] };
    view.shortcutEdits["global:ctrl-a"].actionInput.type("tab.new", cx);
    expect(view.shortcutConflict).toBeNull();
    view.shortcutConflict = { entry, keys: "ctrl-b", action: "app.help", conflicts: [view.shortcutConfig.entries.find((item: any) => item.keys === "ctrl-b")] };
    control(tree(), "st-keys-cancel-edit")!.click!(null, cx);
    expect(view.shortcutConflict).toBeNull();
    expect(view.shortcutEdits["global:ctrl-a"]).toBeUndefined();

    control(tree(), "st-keys-edit-global-ctrl-a")!.click!(null, cx);
    view.shortcutEdits["global:ctrl-a"].keysInput.type("ctrl-b", cx);
    view.shortcutEdits["global:ctrl-a"].actionInput.type("app.help", cx);
    control(tree(), "st-keys-save-edit")!.click!(null, cx);
    expect(control(tree(), "st-keys-conflict-replace")).toBeDefined();
    control(tree(), "st-keys-conflict-replace")!.click!(null, cx);
    await settleTasks();
    await settleTasks();
    expect(view.shortcutConflict).toBeNull();
    expect(view.shortcutEdits["global:ctrl-a"]).toBeUndefined();
    expect(JSON.parse(disk.keysRaw!)).toEqual({ global: { "ctrl-b": "app.help" } });
  } finally {
    cleanup();
  }
});

test("Keyboard repairs layout.select and layout.resize while preserving valid sibling args", async () => {
  resetDisk(null);
  disk.keysRaw = JSON.stringify({
    global: { "ctrl-a": "app.help" },
    "layout:repair": {
      "ctrl-a": { command: "layout.select", args: { stack: "missing", child: "missing" } },
      "ctrl-b": { command: "layout.resize", args: { id: "missing", px: 240 } },
    },
  });
  shown.name = "repair";
  otherLayouts.repair = {
    id: "root",
    type: "row",
    children: [{ id: "stack", type: "stack", children: [{ id: "child", type: "block" }] }],
  };
  const { view, cx, tree, settleTasks, cleanup } = keyboardHarness();
  try {
    await settleTasks();
    const fix = control(tree(), "st-keys-fix-ctrl-a-select-stack-child-layout:repair");
    expect(fix).toBeDefined();
    fix!.click!(null, cx);
    await settleTasks();
    await settleTasks();
    const resizeFix = control(tree(), "st-keys-fix-ctrl-b-node-child-layout:repair");
    expect(resizeFix).toBeDefined();
    resizeFix!.click!(null, cx);
    await settleTasks();
    await settleTasks();
    expect(JSON.parse(disk.keysRaw!)).toEqual({
      global: { "ctrl-a": "app.help" },
      "layout:repair": {
        "ctrl-a": { command: "layout.select", args: { stack: "stack", child: "child" } },
        "ctrl-b": { command: "layout.resize", args: { id: "child", px: 240 } },
      },
    });
  } finally {
    cleanup();
    shown.name = "example";
    delete otherLayouts.repair;
  }
});

test("Keyboard repairs global issues into the active layout and keeps scoped repairs local", async () => {
  resetDisk(null);
  disk.keysRaw = JSON.stringify({
    global: { "ctrl-a": "layout.hide:missing" },
    terminal: { "ctrl-b": "layout.hide:missing" },
  });
  shown.name = "repair";
  otherLayouts.repair = { id: "root", type: "row", children: [{ id: "child", type: "block" }] };
  const { cx, tree, text, settleTasks, cleanup } = keyboardHarness();
  try {
    await settleTasks();
    expect(control(tree(), "st-keys-issues-banner")).toBeDefined();
    const globalFix = control(tree(), "st-keys-fix-ctrl-a-node-child-global");
    expect(globalFix).toBeDefined();
    globalFix!.click!(null, cx);
    await settleTasks();
    await settleTasks();
    expect(JSON.parse(disk.keysRaw!)).toEqual({
      global: { "ctrl-a": "layout.hide:missing" },
      terminal: { "ctrl-b": "layout.hide:missing" },
      "layout:repair": { "ctrl-a": "layout.hide:child" },
    });
    expect(control(tree(), "st-keys-fix-ctrl-a-node-child-global")).toBeUndefined();
    expect(text()).toContain("1 layout binding issue · repair");

    const terminalFix = control(tree(), "st-keys-fix-ctrl-b-node-child-terminal");
    expect(terminalFix).toBeDefined();
    terminalFix!.click!(null, cx);
    await settleTasks();
    await settleTasks();
    expect(JSON.parse(disk.keysRaw!)).toEqual({
      global: { "ctrl-a": "layout.hide:missing" },
      terminal: { "ctrl-b": "layout.hide:child" },
      "layout:repair": { "ctrl-a": "layout.hide:child" },
    });
    expect(control(tree(), "st-keys-issues-banner")).toBeUndefined();
  } finally {
    cleanup();
    shown.name = "example";
    delete otherLayouts.repair;
  }
});

test("Keyboard gives immediate draft errors, supports cancel, and allows unrelated edits and reset-layout around bad objects", async () => {
  resetDisk(null);
  disk.keysRaw = JSON.stringify({
    global: {
      "ctrl-a": "app.help",
      "ctrl-b": { command: "app.help", args: null },
      "ctrl-c": { command: "app.help", args: null },
    },
    "layout:example": { "ctrl-d": "terminal" },
  });
  const { view, cx, tree, settleTasks, cleanup } = keyboardHarness();
  try {
    await settleTasks();
    const good = view.shortcutConfig.entries.find((entry: any) => entry.keys === "ctrl-a");
    view.saveShortcut(good, "ctrl-z", "app.help", cx);
    await settleTasks();
    await settleTasks();
    expect(JSON.parse(disk.keysRaw!)).toMatchObject({ global: { "ctrl-z": "app.help", "ctrl-b": { args: null }, "ctrl-c": { args: null } } });

    const broken = view.shortcutConfig.entries.find((entry: any) => entry.keys === "ctrl-b");
    view.removeShortcut(broken, cx);
    await settleTasks();
    await settleTasks();
    expect(JSON.parse(disk.keysRaw!).global["ctrl-b"]).toBeUndefined();

    control(tree(), "st-keys-reset-layout")!.click!(null, cx);
    await settleTasks();
    await settleTasks();
    expect(JSON.parse(disk.keysRaw!)).toEqual({
      global: { "ctrl-z": "app.help", "ctrl-c": { command: "app.help", args: null } },
    });

    view.newShortcut({}, cx);
    tree();
    const draft = view.shortcutEdits["new:"];
    draft.keysInput.type("ctrl-y", cx);
    draft.actionInput.type('{"command":"app.help","args":null}', cx);
    expect(control(tree(), "st-keys-edit-error")).toBeDefined();
    const writesBeforeBadApply = disk.writes;
    control(tree(), "st-keys-save-edit")!.click!(null, cx);
    expect(disk.writes).toBe(writesBeforeBadApply);
    expect(disk.toasts.at(-1).title).toBe("Invalid shortcut");
    control(tree(), "st-keys-cancel-edit")!.click!(null, cx);
    expect(view.shortcutNew).toBe(false);
    expect(view.shortcutEdits["new:"]).toBeUndefined();
  } finally {
    cleanup();
  }
});

test("Keyboard restores defaults via UI confirmation without app.reset and fails closed without native validation", async () => {
  resetDisk(null);
  runCommands.length = 0;
  disk.keysRaw = JSON.stringify({ global: { "ctrl-a": "tab.new" } });
  const { view, cx, tree, settleTasks, cleanup } = keyboardHarness();
  try {
    await settleTasks();
    const resetButton = () => control(tree(), "st-keys-reset-defaults")!;
    expect([...renderedItems(resetButton())]).toContain("Restore platform defaults");

    resetButton().click!(null, cx);
    expect(view.shortcutDefaultsConfirm).toBe(true);
    expect(disk.writes).toBe(0);
    expect(runCommands).toEqual([]);
    expect([...renderedItems(resetButton())]).toContain("Confirm restore defaults");

    control(tree(), "st-keys-edit-global-ctrl-a")!.click!(null, cx);
    expect(view.shortcutDefaultsConfirm).toBe(false);
    expect([...renderedItems(resetButton())]).toContain("Restore platform defaults");
    control(tree(), "st-keys-cancel-edit")!.click!(null, cx);

    resetButton().click!(null, cx);
    expect(view.shortcutDefaultsConfirm).toBe(true);
    view.refreshShortcuts(cx);
    await settleTasks();
    expect(view.shortcutDefaultsConfirm).toBe(false);
    expect(disk.writes).toBe(0);

    resetButton().click!(null, cx);
    expect([...renderedItems(resetButton())]).toContain("Confirm restore defaults");
    resetButton().click!(null, cx);
    await settleTasks();
    await settleTasks();
    expect(disk.writes).toBe(1);
    expect(runCommands).toEqual([]);
    expect(disk.keysRaw).toBe(JSON.stringify({ global: { "ctrl-a": "app.help" } }));
    expect([...renderedItems(resetButton())]).toContain("Restore platform defaults");
  } finally {
    cleanup();
  }

  resetDisk(null);
  disk.keysRaw = JSON.stringify({ global: { "ctrl-a": "tab.new" } });
  const missingValidator = keyboardHarness({ validateKeysText: undefined });
  try {
    await missingValidator.settleTasks();
    expect(missingValidator.view.shortcutConfig.locked).toBe(true);
    expect(control(missingValidator.tree(), "st-keys-error")).toBeDefined();
    expect(control(missingValidator.tree(), "st-keys-add")).toBeUndefined();
    missingValidator.view.saveShortcut({ scope: "global", keys: "ctrl-a", locked: false }, "ctrl-z", "app.help", missingValidator.cx);
    expect(disk.writes).toBe(0);
    expect(disk.toasts.at(-1).title).toBe("Shortcuts locked");
  } finally {
    missingValidator.cleanup();
  }
});

test("Keyboard guards concurrent saves, handles alias/macOS conflicts, prunes orphan drafts, and unlocks reordered escape hatch", async () => {
  resetDisk(null);
  disk.keysRaw = JSON.stringify({ global: { "ctrl-a": "app.help", "ctrl-b": "tab.new" } });
  const guard = keyboardHarness();
  try {
    await guard.settleTasks();
    const pending = delayNextWrite();
    const first = guard.view.shortcutConfig.entries.find((item: any) => item.keys === "ctrl-a");
    guard.view.saveShortcut(first, "ctrl-z", "app.help", guard.cx);
    await pending.started;
    expect(guard.view.shortcutSaving).toBe(true);
    const toastsBefore = disk.toasts.length;
    guard.view.saveShortcut(first, "ctrl-y", "app.help", guard.cx);
    guard.view.removeShortcut(first, guard.cx);
    guard.view.resetDefaultShortcuts(guard.cx);
    expect(disk.writes).toBe(1);
    expect(disk.toasts.length).toBe(toastsBefore);
    expect(guard.view.shortcutDefaultsConfirm).toBe(false);
    pending.release();
    await guard.settleTasks();
    await guard.settleTasks();
    expect(guard.view.shortcutSaving).toBe(false);
    expect(JSON.parse(disk.keysRaw!)).toEqual({ global: { "ctrl-b": "tab.new", "ctrl-z": "app.help" } });
  } finally {
    guard.cleanup();
  }

  resetDisk(null);
  platform = "macos";
  disk.keysRaw = JSON.stringify({ global: { "ctrl-cmd-a": "app.help", "cmd-ctrl-a": "tab.new", "secondary-b": "space.new" } });
  const aliasHarness = keyboardHarness();
  try {
    await aliasHarness.settleTasks();
    expect(control(aliasHarness.tree(), "st-keys-edit-global-ctrl-alt-shift-escape")).toBeUndefined();
    expect(control(aliasHarness.tree(), "st-keys-remove-global-ctrl-alt-shift-escape")).toBeUndefined();

    control(aliasHarness.tree(), "st-keys-edit-global-ctrl-cmd-a")!.click!(null, aliasHarness.cx);
    aliasHarness.view.shortcutEdits["global:ctrl-cmd-a"].keysInput.type("cmd-ctrl-a", aliasHarness.cx);
    control(aliasHarness.tree(), "st-keys-save-edit")!.click!(null, aliasHarness.cx);
    expect(control(aliasHarness.tree(), "st-keys-conflict-replace")).toBeDefined();
    control(aliasHarness.tree(), "st-keys-conflict-replace")!.click!(null, aliasHarness.cx);
    await aliasHarness.settleTasks();
    await aliasHarness.settleTasks();
    expect(JSON.parse(disk.keysRaw!)).toEqual({ global: { "cmd-ctrl-a": "app.help", "secondary-b": "space.new" } });
    expect(disk.toasts.some((toast) => toast.title === "Edited shortcut removed")).toBe(false);

    control(aliasHarness.tree(), "st-keys-add")!.click!(null, aliasHarness.cx);
    aliasHarness.view.shortcutEdits["new:"].keysInput.type("cmd-b", aliasHarness.cx);
    aliasHarness.view.shortcutEdits["new:"].actionInput.type("app.help", aliasHarness.cx);
    control(aliasHarness.tree(), "st-keys-save-edit")!.click!(null, aliasHarness.cx);
    expect(aliasHarness.view.shortcutConflict?.conflicts.map((item: any) => item.keys)).toEqual(["secondary-b"]);
    control(aliasHarness.tree(), "st-keys-conflict-replace")!.click!(null, aliasHarness.cx);
    await aliasHarness.settleTasks();
    await aliasHarness.settleTasks();
    expect(JSON.parse(disk.keysRaw!)).toEqual({ global: { "cmd-ctrl-a": "app.help", "cmd-b": "app.help" } });

    control(aliasHarness.tree(), "st-keys-edit-global-cmd-ctrl-a")!.click!(null, aliasHarness.cx);
    aliasHarness.view.shortcutEdits["global:cmd-ctrl-a"].keysInput.type("cmd-b", aliasHarness.cx);
    control(aliasHarness.tree(), "st-keys-save-edit")!.click!(null, aliasHarness.cx);
    expect(control(aliasHarness.tree(), "st-keys-conflict")).toBeDefined();
    disk.keysRaw = JSON.stringify({ global: { "cmd-b": "app.help" } });
    aliasHarness.view.refreshShortcuts(aliasHarness.cx);
    await aliasHarness.settleTasks();
    expect(aliasHarness.view.shortcutEdits["global:cmd-ctrl-a"]).toBeUndefined();
    expect(aliasHarness.view.shortcutConflict).toBeNull();
    expect(control(aliasHarness.tree(), "st-keys-conflict")).toBeUndefined();
    expect(disk.toasts.at(-1).title).toBe("Edited shortcut removed");
  } finally {
    platform = "linux";
    aliasHarness.cleanup();
  }

  resetDisk(null);
  disk.keysRaw = JSON.stringify({ global: { "shift-ctrl-alt-escape": "app.reset", "ctrl-a": "app.help" } });
  const hatchHarness = keyboardHarness();
  try {
    await hatchHarness.settleTasks();
    expect(control(hatchHarness.tree(), "st-keys-edit-global-ctrl-alt-shift-escape")).toBeUndefined();
    expect(control(hatchHarness.tree(), "st-keys-remove-global-ctrl-alt-shift-escape")).toBeUndefined();
    const removeReordered = control(hatchHarness.tree(), "st-keys-remove-global-shift-ctrl-alt-escape");
    expect(removeReordered).toBeDefined();
    removeReordered!.click!(null, hatchHarness.cx);
    await hatchHarness.settleTasks();
    await hatchHarness.settleTasks();
    expect(JSON.parse(disk.keysRaw!)).toEqual({ global: { "ctrl-a": "app.help" } });
    expect(values.validateKeysText(disk.keysRaw!).ok).toBe(true);
  } finally {
    hatchHarness.cleanup();
  }
});

test("Keyboard stops a stale optimistic write and can recover a locked file with defaults", async () => {
  resetDisk(null);
  disk.keysRaw = JSON.stringify({ global: { "ctrl-a": "app.help" } });
  const firstHarness = keyboardHarness();
  try {
    await firstHarness.settleTasks();
    disk.race = JSON.stringify({ global: { "ctrl-a": "tab.new" } });
    const entry = firstHarness.view.shortcutConfig.entries.find((item: any) => item.scope === "global" && item.keys === "ctrl-a");
    firstHarness.view.saveShortcut(entry, "ctrl-b", "app.help", firstHarness.cx);
    await firstHarness.settleTasks();
    await firstHarness.settleTasks();
    expect(JSON.parse(disk.keysRaw!)).toEqual({ global: { "ctrl-a": "tab.new" } });
    expect(disk.toasts.at(-1).body).toContain("Reload shortcuts before trying again");
  } finally {
    firstHarness.cleanup();
  }

  resetDisk(null);
  disk.keysRaw = "{";
  disk.keysError = "keys.json was not applied";
  const lockedHarness = keyboardHarness();
  try {
    await lockedHarness.settleTasks();
    expect(lockedHarness.view.shortcutConfig.locked).toBe(true);
    lockedHarness.view.resetDefaultShortcuts(lockedHarness.cx);
    lockedHarness.view.resetDefaultShortcuts(lockedHarness.cx);
    await lockedHarness.settleTasks();
    await lockedHarness.settleTasks();
    expect(disk.keysRaw).toBe(JSON.stringify({ global: { "ctrl-a": "app.help" } }));
    expect(lockedHarness.view.shortcutConfig.locked).toBe(false);
    expect(control(lockedHarness.tree(), "st-keys-error")).toBeUndefined();
    expect(control(lockedHarness.tree(), "st-keys-add")).toBeDefined();
  } finally {
    lockedHarness.cleanup();
  }
});

test("Keyboard records live keystrokes, validates conflicts inline, cancels safely, and clears stale conflicts on reset", async () => {
  resetDisk(null);
  platform = "macos";
  captureWaiters.length = 0;
  captureCancels = 0;
  disk.keysRaw = JSON.stringify({
    global: { "cmd-a": "app.help", "cmd-b": "layout.toggle:sidebar" },
    "layout:example": { "cmd-b": "layout.toggle:left-col" },
  });
  const harness = keyboardHarness();
  try {
    await harness.settleTasks();
    const row = harness.view.shortcutConfig.entries.find((item: any) => item.scope === "global" && item.keys === "cmd-a");
    harness.view.openShortcutEditor(row, harness.cx);

    // 1. Start recording on existing row: renders Stop recording + hint.
    let tree = harness.tree();
    expect(control(tree, "st-keys-record-key")).toBeDefined();
    expect(control(tree, "st-keys-recording-hint")).toBeUndefined();
    control(tree, "st-keys-record-key").click(null, harness.cx);
    expect(harness.view.shortcutCapturing).toBe("global:cmd-a");
    tree = harness.tree();
    expect(control(tree, "st-keys-recording-hint")).toBeDefined();

    // 2. Native capture resolves with an already-bound chord (`cmd-b`): auto-fills and flags conflict immediately.
    captureWaiters.shift()?.("cmd-b");
    await harness.settleTasks();
    expect(harness.view.shortcutCapturing).toBeNull();
    const draft = harness.view.shortcutEdits["global:cmd-a"];
    expect(draft.keys).toBe("cmd-b");
    expect(draft.keysInput.value()).toBe("cmd-b");
    expect([...renderedItems(control(harness.tree(), "st-keys-edit-label")!)]).toContain("⌘B");
    expect(draft.conflict?.message).toContain("cmd-b");
    expect(control(harness.tree(), "st-keys-edit-conflict")).toBeDefined();
    expect(control(harness.tree(), "st-keys-edit-replace")).toBeDefined();

    // 3. Start recording again, then focus the text input manually: cancels backend capture cleanly.
    control(harness.tree(), "st-keys-record-key").click(null, harness.cx);
    expect(harness.view.shortcutCapturing).toBe("global:cmd-a");
    const cancelsBefore = captureCancels;
    draft.keysInput.focus(harness.cx);
    expect(harness.view.shortcutCapturing).toBeNull();
    expect(captureCancels).toBe(cancelsBefore + 1);

    // 4. Start recording again, then cancel via null resolution (e.g. Esc / window deactivate): keeps prior draft value.
    control(harness.tree(), "st-keys-record-key").click(null, harness.cx);
    expect(harness.view.shortcutCapturing).toBe("global:cmd-a");
    captureWaiters.shift()?.(null);
    await harness.settleTasks();
    expect(harness.view.shortcutCapturing).toBeNull();
    expect(draft.keys).toBe("cmd-b");

    // 5. Start recording again, then switch sections: cancels backend capture cleanly.
    control(harness.tree(), "st-keys-record-key").click(null, harness.cx);
    expect(harness.view.shortcutCapturing).toBe("global:cmd-a");
    const cancelsBeforeSwitch = captureCancels;
    harness.view.selectSection("look", harness.cx);
    expect(harness.view.shortcutCapturing).toBeNull();
    expect(captureCancels).toBe(cancelsBeforeSwitch + 1);

    // 6. Follow-up from #8: stale conflict banner clears after Reset layout overrides & Restore platform defaults.
    harness.view.selectSection("keyboard", harness.cx);
    await harness.settleTasks();
    const freshRow = harness.view.shortcutConfig.entries.find((item: any) => item.scope === "global" && item.keys === "cmd-a");
    harness.view.saveShortcut(freshRow, "cmd-b", "app.help", harness.cx);
    expect(harness.view.shortcutConflict).not.toBeNull();
    expect(control(harness.tree(), "st-keys-conflict")).toBeDefined();
    harness.view.resetLayoutShortcuts("example", harness.cx);
    await harness.settleTasks();
    await harness.settleTasks();
    expect(harness.view.shortcutConflict).toBeNull();
    expect(control(harness.tree(), "st-keys-conflict")).toBeUndefined();

    // Same for Restore platform defaults when conflict banner is open.
    const rowAfterReset = harness.view.shortcutConfig.entries.find((item: any) => item.scope === "global" && item.keys === "cmd-a");
    harness.view.saveShortcut(rowAfterReset, "cmd-b", "app.help", harness.cx);
    expect(harness.view.shortcutConflict).not.toBeNull();
    harness.view.resetDefaultShortcuts(harness.cx);
    harness.view.resetDefaultShortcuts(harness.cx);
    await harness.settleTasks();
    await harness.settleTasks();
    expect(harness.view.shortcutConflict).toBeNull();
    expect(control(harness.tree(), "st-keys-conflict")).toBeUndefined();
  } finally {
    harness.cleanup();
  }
});

test("Keyboard supports Search by key capture, multi-word search, and clear button", async () => {
  resetDisk(null);
  platform = "macos";
  captureWaiters.length = 0;
  captureCancels = 0;
  disk.keysRaw = JSON.stringify({
    global: { "cmd-w": "tab.close", "cmd-shift-w": "pane.close", "cmd-b": "layout.toggle:sidebar" },
  });
  const harness = keyboardHarness();
  try {
    await harness.settleTasks();
    harness.view.shortcutScope = "terminal";
    expect(control(harness.tree(), "st-keys-search-record")).toBeDefined();
    control(harness.tree(), "st-keys-search-record").click(null, harness.cx);
    expect(harness.view.shortcutCapturing).toBe("search");
    expect(control(harness.tree(), "st-keys-search-hint")).toBeDefined();

    captureWaiters.shift()?.("cmd-shift-w");
    await harness.settleTasks();
    expect(harness.view.shortcutCapturing).toBeNull();
    expect(harness.view.shortcutInput.value()).toBe("cmd-shift-w");
    expect(harness.view.shortcutScope).toBe("All");
    expect(control(harness.tree(), "st-keys-search-clear")).toBeDefined();
    expect(harness.text()).toContain("pane.close");
    expect(harness.text()).not.toContain("tab.close");

    control(harness.tree(), "st-keys-search-clear").click(null, harness.cx);
    expect(harness.view.shortcutInput.value()).toBe("");
    expect(control(harness.tree(), "st-keys-search-clear")).toBeUndefined();
  } finally {
    harness.cleanup();
  }
});

test("Keyboard inline Replace button overwrites conflicting binding in one click", async () => {
  resetDisk(null);
  platform = "macos";
  disk.keysRaw = JSON.stringify({
    global: { "cmd-w": "tab.close", "cmd-shift-w": "pane.close" },
  });
  const harness = keyboardHarness();
  try {
    await harness.settleTasks();
    const row = harness.view.shortcutConfig.entries.find((item: any) => item.scope === "global" && item.keys === "cmd-shift-w");
    harness.view.openShortcutEditor(row, harness.cx);
    const draft = harness.view.shortcutEdits["global:cmd-shift-w"];
    draft.keysInput.type("cmd-w", harness.cx);
    const tree = harness.tree();
    expect(control(tree, "st-keys-edit-conflict")).toBeDefined();
    expect(control(tree, "st-keys-edit-replace")).toBeDefined();
    control(tree, "st-keys-edit-replace").click(null, harness.cx);
    await harness.settleTasks();
    await harness.settleTasks();
    expect(JSON.parse(disk.keysRaw!)).toEqual({ global: { "cmd-w": "pane.close" } });
    expect(harness.view.shortcutConflict).toBeNull();
    expect(harness.view.shortcutEdits["global:cmd-shift-w"]).toBeUndefined();
  } finally {
    harness.cleanup();
  }
});

test("Keyboard inputs and adjacent controls stop left mouse-down propagation", async () => {
  resetDisk(null);
  platform = "macos";
  disk.keysRaw = JSON.stringify({
    global: { "cmd-w": "tab.close", "cmd-shift-w": "pane.close" },
  });
  const harness = keyboardHarness();
  try {
    await harness.settleTasks();
    harness.view.shortcutInput.set_value("cmd");
    harness.view.newShortcut({}, harness.cx);
    const tree = harness.tree();

    const assertStops = (node: Rendered | undefined, label: string) => {
      expect(node?.mouseDownLeft, `${label} should define left on_mouse_down`).toBeFunction();
      let stopped = 0;
      node!.mouseDownLeft!(null, { stop_propagation: () => { stopped++; } });
      expect(stopped, `${label} should call cx.stop_propagation()`).toBe(1);
    };

    const searchField = control(tree, "st-keys-search-field");
    expect(searchField?.mouseDownLeft).toBeFunction();
    let stopped = 0;
    expect(harness.view.shortcutSearchFocused).toBe(false);
    searchField!.mouseDownLeft!(null, { stop_propagation: () => { stopped++; } });
    expect(stopped).toBe(1);
    expect(harness.view.shortcutSearchFocused).toBe(true);

    assertStops(control(tree, "st-keys-search-clear"), "st-keys-search-clear");
    assertStops(control(tree, "st-keys-search-record"), "st-keys-search-record");
    assertStops(control(tree, "st-keys-record-key"), "st-keys-record-key");
    for (const id of ["st-keys-edit-scope", "st-keys-edit-key", "st-keys-edit-action"]) {
      assertStops(parentOf(tree, id), `wrapper around ${id}`);
    }
  } finally {
    harness.cleanup();
  }
});

test("Settings uses t.border rather than fill token t.input for borders", async () => {
  const files = new Bun.Glob("**/*.js").scanSync({ cwd: new URL("../defaults/frame/settings/", import.meta.url).pathname, absolute: true });
  for (const file of files) expect(await Bun.file(file).text()).not.toMatch(/\.border_color\([^)]*\bt\.input\b/);
});
