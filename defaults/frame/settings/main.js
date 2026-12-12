// App-owned settings mod. Writes changes immediately; no Save step.

import { View, div, svg, image } from "gpui-kit";
import { v_flex, h_flex, Scrollbar, InputState, Input, Popup } from "gpui-base";
import { hc, exec, run, theme, themes, fonts, updates, telemetry, settings, layout, layoutOptions, unavailableLayoutOptions, layouts, shared, appHome, readTextFile, writeTextFile, playSound, props, closeOverlay, openOverlay, notify, window, commands, defaultKeysText, validateKeysText, normalizeKeyChord, captureKeystroke, cancelKeystrokeCapture } from "herdr";
import { buildScopePills, computeOverrides, diagnoseLayoutBindings, filterShortcuts, parseKeysConfig, findChordConflicts, patchKeysText, resetLayoutOverrides, collectLayoutIndex } from "./shortcuts.js";

const I = (name) => `frame/settings/${name}.svg`;
const NODE_CANDIDATES = ["node", "/opt/homebrew/bin/node", "/usr/local/bin/node"];

function openHerd(tab, herdSsh) {
  return openOverlay({ mod: "machine-add", kind: "dialog", width: 620, modal: true, props: { tab, herdSsh } });
}

async function herdCommand(args) {
  const r = await hc(["--json", ...args]);
  let value;
  try { value = JSON.parse(r.stdout || r.stderr); } catch {}
  if (r.code === 0 && value) return value;
  throw Object.assign(new Error(value?.error?.message ?? (r.stderr || r.stdout || "Herdr core didn't answer.").trim()),
    { kind: value?.error?.kind });
}

function accessLabel(member) {
  return member.outbound === "everyone" && !member.expires_at ? "Full access" : "Limited access";
}

const SECTIONS = [
  { id: "look", title: "Look", icon: "palette" },
  { id: "keyboard", title: "Keyboard", icon: "keyboard" },
  { id: "machines", title: "Your herd", icon: "server" },
  { id: "hooks", title: "Hooks", icon: "hooks" },
  { id: "alerts", title: "Alerts", icon: "bell" },
  { id: "updates", title: "Updates", icon: "refresh" },
  { id: "privacy", title: "Privacy", icon: "shield" },
];

const LOOKS = { main: "Herdr", terminals: "Terminals", win98: "Herdr 98" };
const APPEARANCES = [
  [null, "System"],
  ["light", "Light"],
  ["dark", "Dark"],
];

// What the app uses when settings.json names no font (settings.rs).
const DEFAULT_FONT = "JetBrains Mono";
const DEFAULT_UI_FONT = "Geist";
const SHORTCUT_TYPES = {
  command: "Command", object: "Command with arguments", send: "Send text", mod: "Mod command",
  terminal: "Terminal passthrough", reserved: "Locked · System shortcut", unknown: "Invalid action",
};

export default class Settings extends View {
  init(_props, cx) {
    const asked = props()?.section;
    this.section = SECTIONS.some((s) => s.id === asked) ? asked : "look";
    this.picking = null; // "font" | "ui_font" | "wsl" while its list is open
    this.filter = "";
    this.fontInput = InputState.new({ placeholder: "Type to search fonts" });
    this.fontInput.on("change", (_e, cx) => { this.filter = this.fontInput.value(); cx.notify(); });
    this.shortcutInput = InputState.new({ placeholder: "Search command or shortcut (e.g. pane close, cmd+w)" });
    this.shortcutSearchFocused = false;
    this.shortcutInput.on("change", (_e, cx) => cx.notify());
    this.shortcutInput.on("focus", (_e, cx) => { this.shortcutSearchFocused = true; if (this.shortcutCapturing) this.stopShortcutCapture(cx); cx.notify(); });
    this.shortcutInput.on("blur", (_e, cx) => { this.shortcutSearchFocused = false; cx.notify(); });
    this.shortcutScope = "All";
    this.shortcutRaw = undefined;
    this.shortcutIgnoreErrorRaw = null;
    this.shortcutSaving = false;
    this.shortcutEdits = Object.create(null);
    this.shortcutConflict = null;
    this.shortcutNew = false;
    this.shortcutDefaultsConfirm = false;
    this.shortcutCapturing = null;
    this.shortcutCaptureSeq = 0;
    this.renameInput = InputState.new();
    this.renameInput.on("focus", (_e, cx) => { this.renameFocused = true; cx.notify(); });
    this.renameInput.on("blur", (_e, cx) => { this.renameFocused = false; cx.notify(); });
    this.renameInput.on("change", (_e, cx) => { if (this.machineEdit?.action === "rename") this.machineEdit.name = this.renameInput.value(); cx.notify(); });
    this.renameInput.on("submit", (_e, cx) => {
      const edit = this.machineEdit;
      if (edit?.action === "rename") this.machineAction(edit.machine, "rename", cx, edit.name);
    });
    this.person = {};
    this.raw = null;
    this.previews = Object.create(null);
    this.previewsOf = "";
    this.layoutTitles = Object.create(null);
    this.showData = false;
    this.machineList = null;
    this.machineLoading = false;
    this.machineError = null;
    this.machineBusy = {};
    this.machineResults = {};
    this.machineEdit = null;
    this.machineNotice = null;
    this.wslDistros = [];
    this.wslListError = null;
    this.nodeBin = null;
    this.hookState = null;
    this.hookLoading = false;
    this.hookError = null;
    this.hookBusy = {};
    this.hookNotice = null;
    this.handle = cx.focus_handle();
    this.handle.focus();
    if (this.section === "keyboard") this.refreshShortcuts(cx);
    cx.spawn(async (cx) => {
      await this.load();
      if (this.section === "machines") await this.loadMachines();
      if (this.section === "hooks") await this.loadHooks();
      cx.notify();
    });
    // After "Check now": follow the look (the answer comes from the app), then
    // "Up to date" for a moment.
    cx.timer.every(300, (cx) => {
      if (!this.asked) return;
      if (updates().checking) this.asked = Date.now();
      else if (Date.now() - this.asked >= 3000) this.asked = null;
      cx.notify();
    });
    cx.timer.every(3000, (cx) => {
      if (this.section !== "machines") return;
      cx.spawn(async (cx) => {
        await this.loadMachines();
        cx.notify();
      });
    });
  }

  file() {
    return `${appHome()}/settings.json`;
  }

  // Each layout file may name itself and a picture of itself.
  loadPreviews(names, cx) {
    const key = names.join("\n");
    this.previewsOf = key;
    cx.spawn(async (cx) => {
      const previews = Object.create(null);
      const titles = Object.create(null);
      for (const name of names) {
        try {
          const { title, preview } = JSON.parse((await readTextFile(`${appHome()}/layouts/${name}.json`)) ?? "{}");
          if (typeof preview === "string" && preview) previews[name] = preview;
          if (typeof title === "string" && title.trim()) titles[name] = title.trim();
        } catch {}
      }
      if (this.previewsOf !== key) return;
      this.previews = previews;
      this.layoutTitles = titles;
      cx.notify();
    });
  }

  // `broken`: settings.json doesn't parse (mid-edit), or isn't an object, so
  // nothing may be written over it.
  async load() {
    this.raw = await readTextFile(this.file());
    try {
      const person = this.raw ? JSON.parse(this.raw) : {};
      this.broken = !person || typeof person !== "object" || Array.isArray(person);
      this.person = this.broken ? {} : person;
    } catch {
      this.person = {};
      this.broken = true;
    }
  }

  // Changes settings.json the way an agent would: read, change, write back
  // only if nobody changed it meanwhile (else read again and redo). Says so
  // when it couldn't.
  change(edit, cx) {
    cx.spawn(async (cx) => {
      const failed = await this.save(edit);
      if (failed) notify({ ...failed, level: "error" });
      cx.notify();
    });
  }

  // The toast saying why `edit` wasn't written, or null once it is.
  async save(edit) {
    let error;
    for (let attempt = 0; attempt < 3; attempt++) {
      let next;
      try {
        await this.load();
        if (this.broken) return { title: "settings.json has errors: fix it first" };
        next = JSON.parse(JSON.stringify(this.person));
        edit(next);
      } catch (e) {
        return { title: "Cannot read settings.json", body: String(e?.message ?? e) };
      }
      try {
        await writeTextFile(this.file(), JSON.stringify(next, null, 2) + "\n", this.raw);
        this.person = next;
        return null;
      } catch (e) {
        error = e;
      }
    }
    return { title: "Not saved to settings.json", body: String(error?.message ?? error) };
  }

  close() {
    this.stopShortcutCapture(null);
    closeOverlay(props().overlay);
  }

  // Pieces ---------------------------------------------------------------

  heading(t, text, count) {
    return h_flex().items_center().gap(6).px(2).pb(8).text_size(13).font_semibold().text_color(t.foreground)
      .child(text)
      .when(count !== undefined, (el) => el.child(div().text_color(t.muted).font_medium().child(String(count))));
  }

  caption(t, text) {
    return div().px(2).pt(8).text_size(12).line_height("17px").text_color(t.muted).child(text);
  }

  rows(t, rows) {
    return v_flex().w_full().children(rows.map((row, i) => i ? row.border_t(1).border_color(t.border) : row));
  }

  card(t, rows) {
    return this.rows(t, rows).rounded(11).overflow_hidden().border_1().border_color(t.border).bg(t.surface);
  }

  group(t, title, rows, caption) {
    return v_flex().w_full()
      .child(this.heading(t, title))
      .child(this.card(t, rows))
      .when(Boolean(caption), (el) => el.child(this.caption(t, caption)));
  }

  // One setting: what it is on the left, the control on the right.
  row(t, title, about, control) {
    return h_flex()
      .w_full()
      .min_h(52)
      .px(16)
      .py(12)
      .gap(12)
      .items_center()
      .flex_wrap()
      .child(
        v_flex()
          .flex_grow(1)
          .flex_basis(130)
          .min_w(0)
          .gap(3)
          .child(div().text_size(13.5).text_color(t.foreground).child(title))
          .when(Boolean(about), (el) => el.child(div().text_size(12).line_height("17px").text_color(t.muted).child(about))),
      )
      .child(div().flex_none().max_w_full().child(control));
  }

  button(t, id, label, onClick) {
    return div()
      .id(id)
      .px(12)
      .py(5)
      .rounded(7)
      .border_1()
      .border_color(t.border)
      .bg(t.raised)
      .cursor_pointer()
      .text_size(13)
      .text_color(t.foreground)
      .hover((s) => s.bg(t.hover))
      .on_click(onClick)
      .child(label);
  }

  // − value +
  stepper(t, id, value, onMinus, onPlus) {
    const b = (k, label, f) =>
      div()
        .id(`${id}-${k}`)
        .w(28)
        .h(28)
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .text_size(15)
        .text_color(t.muted)
        .hover((s) => s.bg(t.hover).text_color(t.foreground))
        .on_click(f)
        .child(label);
    return h_flex()
      .items_center()
      .rounded(7)
      .border_1()
      .border_color(t.border)
      .bg(t.raised)
      .overflow_hidden()
      .child(b("minus", "\u2212", onMinus))
      .child(div().w(54).text_size(13).text_color(t.foreground).flex().justify_center().child(value))
      .child(b("plus", "+", onPlus));
  }

  toggle(t, id, on, onClick) {
    return div()
      .id(id)
      .w(36)
      .h(20)
      .rounded(10)
      .p(2)
      .cursor_pointer()
      .bg(on ? t.accent : t.hover)
      .flex()
      .when(on, (el) => el.justify_end())
      .on_click(onClick)
      .child(div().w(16).h(16).rounded(8).bg(on ? t.accent_foreground : t.muted));
  }

  // Look -----------------------------------------------------------------

  // A small drawing of each layout, in the theme's colors (as the welcome draws them).
  preview(t, name) {
    const row = () => div().flex().flex_row();
    const col = () => div().flex().flex_col();
    const term = (bg = t.background, edge = t.border) => div().flex_1().rounded(2).bg(bg).border_1().border_color(edge);
    const line = (w, c = t.dim) => div().h(3).w(w).flex_none().rounded(2).bg(c);
    const lines = (n, c) => col().gap(4).p(5).children([...Array(n)].map((_, i) => line(i % 2 ? 22 : 32, c)));
    const frame = (el) => el.size_full().rounded(6).overflow_hidden().border_1().border_color(t.border).bg(t.surface);
    if (name === "main")
      return frame(row()).bg(t.chrome)
        .child(col().w(36).child(lines(4)))
        .child(col().flex_1().min_w(0).pr(5).pb(6)
          .child(row().h(14).items_end().gap(4).pl(8)
            .child(div().w(24).h(10).rounded_t(3).bg(t.background))
            .child(line(14).self_center()))
          .child(row().flex_1().rounded(3).overflow_hidden().bg(t.background)
            .child(col().flex_1().border_r(1).border_color(t.border).child(lines(2)))
            .child(col().flex_1().child(lines(2)))));
    if (name === "terminals") {
      const card = () => col().flex_1().rounded(4).border_1().border_color("#2c2f34").bg("#17191c").child(row().h(7).px(3).items_center().border_b(1).border_color("#25282c").child(line(14, "#5d6168")));
      return frame(col())
        .bg("#131619")
        .p(4)
        .gap(4)
        .child(row().h(10).gap(3).p(1).rounded(4).bg("#1d1f22").child(div().w(30).rounded(3).bg("#34373c").border_1().border_color("#4a4d53")).child(div().w(30)))
        .child(row().flex_1().gap(4).child(card()).child(card()));
    }
    // A layout of the person's own: a plain frame.
    return frame(col()).child(row().h(11).border_b(1).border_color(t.border)).child(row().flex_1().p(4).child(term()));
  }

  pickerTile(t, selected) {
    return v_flex().gap(4).p(3).rounded(8).border_2()
      .border_color(selected ? t.accent : "#00000000")
      .cursor_pointer()
      .hover((s) => s.bg(t.hover));
  }

  layoutTitle(name) {
    return this.layoutTitles?.[name] || (Object.hasOwn(LOOKS, name) ? LOOKS[name] : name);
  }

  layoutThumbnail(t, name, height) {
    const preview = this.previews[name];
    return div().w_full().h(height).overflow_hidden()
      .child(preview ? image(preview).w_full().h(height).rounded(6).border_1().border_color(t.border) : this.preview(t, name));
  }

  layoutTile(t, name, selected, title) {
    return this.pickerTile(t, selected)
      .id(`st-l-${name}`)
      .role("button")
      .accessibility_label(selected ? `${title}, in use` : title)
      .tooltip(title)
      .on_click((_e, cx) => {
        run("layout.switch", { name });
        cx.notify();
      });
  }

  layoutPicker(t, cx) {
    const current = shared("layout") ?? "main";
    // Shipped looks in the welcome's order, then the person's own; new files show up by themselves.
    const shipped = Object.keys(LOOKS);
    const rank = (n) => (shipped.includes(n) ? shipped.indexOf(n) : shipped.length);
    const names = [...layouts()].sort((a, b) => rank(a) - rank(b) || a.localeCompare(b));
    const details = names.includes(current) ? names : [...names, current];
    if (details.join("\n") !== this.previewsOf) this.loadPreviews(details, cx);
    const others = names.filter((name) => name !== current);
    const title = layout()?.title?.trim() || this.layoutTitle(current);
    const options = this.layoutOptionRows(t);
    const active = h_flex().w_full().px(16).py(14).gap(16).items_center().flex_wrap()
      .child(this.layoutTile(t, current, true, title).w(162).max_w_full().child(this.layoutThumbnail(t, current, 86)))
      .child(v_flex().flex_grow(1).flex_basis(125).min_w(0).gap(5)
        .child(h_flex().items_center().flex_wrap().gap(8)
          .child(div().text_size(15).font_semibold().text_color(t.foreground).child(title))
          .child(div().px(7).py(2).rounded(6).bg(t.hover).text_size(11).font_medium().text_color(t.accent).child("In use")))
        .when(!options, (el) => el.child(div().text_size(12).text_color(t.muted).child("This layout has no options."))));
    return v_flex().w_full().gap(26)
      .child(this.group(t, "Layout", options ? [active, options] : [active]))
      .when(others.length > 0, (el) => el.child(v_flex().w_full()
        .child(this.heading(t, "Other layouts", others.length))
        .child(h_flex().w_full().flex_wrap().gap(6)
          .children(others.map((name) => {
            const title = this.layoutTitle(name);
            return this.layoutTile(t, name, false, title)
              .w(98)
              .max_w_full()
              .child(this.layoutThumbnail(t, name, 50))
              .child(div().w_full().truncate().text_size(12).text_color(t.muted).child(title));
          })))));
  }

  layoutOptionRows(t) {
    const shown = layout();
    const unavailable = unavailableLayoutOptions();
    const entries = Object.entries(shown?.options ?? {}).filter(([, option]) => option.kind === "switch" || option.kind === "choice");
    if (!entries.length) return null;

    const name = shared("layout");
    const title = shown.title?.trim() || this.layoutTitle(name);
    const active = layoutOptions();
    const change = (key, edit, cx) => this.change((p) => {
      const layouts = p.layouts;
      const previous = layouts && Object.hasOwn(layouts, name) ? layouts[name] : undefined;
      const ensureMap = (object, path) => {
        if (object !== undefined && (!object || typeof object !== "object" || Array.isArray(object)))
          throw new Error(`${path} must be an object`);
      };
      ensureMap(layouts, "layouts");
      ensureMap(previous, `layouts.${name}`);
      const saved = previous && Object.hasOwn(previous, key) ? previous[key] : undefined;
      p.layouts = { ...layouts, [name]: { ...previous, [key]: edit(saved) } };
    }, cx);

    return v_flex()
      .w_full()
      .child(h_flex().px(16).pt(10).gap(8).flex_wrap().items_center()
        .child(div().text_size(12).font_medium().text_color(t.muted).child(`${title} options`))
        .child(div().text_size(12).text_color(t.muted).child("Only affects this layout.")))
      .child(this.rows(t, entries.map(([key, option]) => {
        const id = `st-opt-${key}`;
        const value = Object.hasOwn(active, key) ? active[key] : option.default;
        const availability = Object.hasOwn(unavailable, key) ? unavailable[key] : null;
        const blocked = availability?.blocked ?? {};
        const missing = [...new Set(Object.values(blocked).flat())].join(", ");
        const description = [option.description, missing && `Requires mod: ${missing}.`].filter(Boolean).join(" ");
        const isSwitch = option.kind === "switch";
        const choose = (value, cx) => change(key, () => isSwitch ? value === "on" : value, cx);
        if (isSwitch && !availability) {
          const control = this.toggle(t, id, value, (_e, cx) => change(key, (saved) => !(typeof saved === "boolean" ? saved : option.default), cx));
          return this.row(t, option.label, description, control);
        }
        const choices = isSwitch ? [{ value: "off", label: "Off" }, { value: "on", label: "On" }] : option.choices;
        const control = this.layoutOptionPicker(t, id, choices, availability ? availability.active : value, choose, blocked);
        return this.row(t, option.label, description, control);
      })));
  }

  layoutOptionPicker(t, id, choices, selected, choose, blocked) {
    return h_flex()
      .max_w(256)
      .flex_wrap()
      .p(2)
      .gap(2)
      .rounded(8)
      .border_1()
      .border_color(t.border)
      .bg(t.background)
      .children(
        choices.map(({ value, label }, index) => {
          const enabled = !Object.hasOwn(blocked, value);
          return div()
            .id(`${id}-${index}`)
            .max_w(240)
            .truncate()
            .tooltip(label)
            .px(12)
            .py(4)
            .rounded(6)
            .text_size(13)
            .when(selected === value, (el) => el.bg(t.raised).text_color(t.foreground).border_1().border_color(t.border))
            .when(selected !== value, (el) => el.text_color(enabled ? t.muted : t.dim))
            .when(enabled, (el) => el.cursor_pointer()
              .when(selected !== value, (el) => el.hover((s) => s.text_color(t.foreground)))
              .on_click((_e, cx) => choose(value, cx)))
            .child(label);
        }),
      );
  }

  segmented(t, id, options, current, select) {
    return h_flex()
      .p(2)
      .gap(2)
      .rounded(8)
      .border_1()
      .border_color(t.border)
      .bg(t.background)
      .children(
        options.map(([value, label]) =>
          div()
            .id(`${id}-${label}`)
            .px(12)
            .py(4)
            .rounded(6)
            .text_size(13)
            .cursor_pointer()
            .when(current === value, (el) => el.bg(t.raised).text_color(t.foreground).border_1().border_color(t.border))
            .when(current !== value, (el) => el.text_color(t.muted).hover((s) => s.text_color(t.foreground)))
            .on_click((_e, cx) => select(value, cx))
            .child(label),
        ),
      );
  }

  appearancePicker(t) {
    return this.segmented(t, "st-ap", APPEARANCES, this.person.appearance ?? null, (value, cx) =>
      this.change((p) => {
        if (value === null) delete p.appearance;
        else p.appearance = value;
      }, cx),
    );
  }

  themePicker(t, light) {
    const s = settings();
    const current = light ? s.theme_light : s.theme_dark;
    return h_flex()
      .max_w_full()
      .flex_wrap()
      .gap(6)
      .children(
        // A theme named like a layout (themes/win98.json) is that layout's own.
        themes()
          .filter((x) => Boolean(x.light) === light && (x.name === shared("layout") || !layouts().includes(x.name)))
          .map(({ name, colors: c }) => {
          const on = name === current;
          const label = name.replace(/[-_]+/g, " ").replace(/(^|\s)\p{L}/gu, (initial) => initial.toUpperCase());
          const dot = (color) => div().w(6).h(6).rounded(3).bg(color);
          return this.pickerTile(t, on)
            .id(`st-t-${name}`)
            .role("button")
            .accessibility_label(label)
            .aria_selected(on)
            .tooltip(label)
            .w(90)
            .on_click((_e, cx) => {
              run("app.theme", { name });
              cx.notify();
            })
            .child(
              v_flex()
                .h(30)
                .w_full()
                .p(5)
                .justify_end()
                .gap(3)
                .rounded(6)
                .border_1()
                .border_color(t.border)
                .bg(c.background)
                .child(div().h(3).w(36).rounded(2).bg(c.terminal_foreground))
                .child(h_flex().gap(4).child(dot(c.accent)).child(dot(c.ansi1)).child(dot(c.ansi2)).child(dot(c.ansi3)).child(dot(c.ansi5))),
            )
            .child(
              div().w_full().truncate().text_center().text_size(11).text_color(on ? t.foreground : t.muted).child(label),
            );
        }),
      );
  }

  // The font in use, written in itself; a click opens the list.
  fontButton(t, which, family, def) {
    const open = this.picking === which;
    const trigger = div()
      .id(`st-f-${which}`)
      .w(200)
      .max_w_full()
      .px(12)
      .py(6)
      .rounded(7)
      .border_1()
      .border_color(open ? t.accent : t.border)
      .bg(t.raised)
      .cursor_pointer()
      .hover((s) => s.bg(t.hover))
      .on_click((_e, cx) => {
        this.picking = open ? null : which;
        this.filter = "";
        this.fontInput.set_value("");
        if (this.picking) this.fontInput.focus();
        else this.handle.focus();
        cx.notify();
      })
      .child(div().font_family(family).text_size(13.5).text_color(t.foreground).child(family));
    return Popup.new(`st-fp-${which}`, trigger)
      .when(open, (el) => el.content(this.fontList(t, which, def)));
  }

  fontList(t, which, def) {
    const q = this.filter.toLowerCase();
    const matches = fonts().filter((f) => f.toLowerCase().includes(q)).slice(0, 200);
    const choose = (name, cx) => {
      this.change((p) => {
        if (name === null) delete p[which];
        else p[which] = name;
      }, cx);
      this.picking = null;
      this.handle.focus();
      cx.notify();
    };
    const item = (id, label, family, onClick) =>
      div()
        .id(id)
        .px(10)
        .py(5)
        .rounded(6)
        .cursor_pointer()
        .hover((s) => s.bg(t.hover))
        .on_click(onClick)
        .child(div().font_family(family).text_size(13.5).text_color(t.foreground).child(label));
    return v_flex()
      .id(`st-font-list-${which}`)
      .w(360)
      .on_mouse_down_out((_e, cx) => {
        this.picking = null;
        this.handle.focus();
        cx.notify();
      })
      .rounded(8)
      .border_1()
      .border_color(t.border)
      .bg(t.background)
      // Let the child's native scroll run before stopping the page's wheel event.
      .on_scroll_wheel((_e, cx) => cx.stop_propagation())
      .child(
        div()
          .px(12)
          .py(8)
          .border_b(1)
          .border_color(t.border)
          .text_size(13)
          .child(Input.new(this.fontInput).h(28).text_color(t.foreground)),
      )
      .child(
        div()
          .id(`st-fl-${which}`)
          .h(200)
          .p(4)
          .overflow_y_scrollbar()
          .when(!q, (el) => el.child(item(`st-fd-${which}`, `Default (${def})`, def, (_e, cx) => choose(null, cx))))
          .children(matches.map((f, i) => item(`st-fi-${which}-${i}`, f, f, (_e, cx) => choose(f, cx)))),
      );
  }

  look(t, cx) {
    const s = settings();
    const p = this.person;
    // Numbers come back from the host as 32-bit floats: 1.1 reads as 1.100000023841858.
    const same = (a, b) => (typeof a === "number" && typeof b === "number" ? Math.abs(a - b) < 1e-4 : a === b);
    const own = (key, composed, def) => !same(p[key] ?? def, composed);
    const size = (key, value, d, cx) => this.change((q) => (q[key] = Math.max(8, Math.min(32, (q[key] ?? value) + d))), cx);
    const step = (key, value, d, lo, hi, cx) => this.change((q) => (q[key] = Math.round(Math.max(lo, Math.min(hi, (q[key] ?? value) + d)) * 100) / 100), cx);
    const fontRow = (which, sizeKey, title, family, def, sizeNow) =>
      this.row(
        t,
        title,
        own(which, family, def) ? "This layout sets its own; yours shows in the others." : null,
        h_flex()
          .max_w_full()
          .flex_wrap()
          .gap(8)
          .items_center()
          .child(this.fontButton(t, which, family, def))
          // The panels' text follows zoom: they size their rows to it.
          .when(Boolean(sizeKey), (el) => el.child(this.stepper(t, `st-${sizeKey}`, `${Math.round(sizeNow)}`, (_e, cx) => size(sizeKey, sizeNow, -1, cx), (_e, cx) => size(sizeKey, sizeNow, 1, cx)))),
      );
    const typography = [
      this.row(
        t,
        "Zoom",
        "Everything: terminals, panels, text.",
        h_flex()
          .gap(8)
          .items_center()
          .child(this.stepper(t, "st-zoom", `${Math.round(s.zoom * 100)}%`, () => run("app.zoom_out"), () => run("app.zoom_in")))
          .child(this.button(t, "st-zoom-reset", "Reset", () => run("app.zoom_reset"))),
      ),
      fontRow("font", "font_size", "Terminal font", s.font_family, DEFAULT_FONT, s.font_size),
      this.row(
        t,
        "Terminal font weight",
        own("font_weight", s.font_weight, 500) ? "This layout sets its own; yours shows in the others." : `Bold text is ${s.font_weight_bold ?? 700} (font_weight_bold in settings.json).`,
        this.stepper(t, "st-font_weight", `${s.font_weight}`, (_e, cx) => step("font_weight", s.font_weight, -100, 100, 900, cx), (_e, cx) => step("font_weight", s.font_weight, 100, 100, 900, cx)),
      ),
      ...[
        ["terminal_line_height", "Terminal line height", 0.8, 2, 0.1],
        ["terminal_cell_width", "Terminal cell width", 0.8, 2, 0.05],
        ["terminal_scroll_speed", "Terminal scroll speed", 0.1, 5, 0.1],
      ].map(([key, title, min, max, step]) => {
        const by = (d) => (_e, cx) => this.change((q) => (q[key] = Math.max(min, Math.min(max, Math.round(Math.round(((q[key] ?? s[key]) + d) / step) * step * 100) / 100))), cx);
        return this.row(
          t, title,
          own(key, s[key], 1) ? "This layout sets its own; yours shows in the others." : null,
          this.stepper(t, `st-${key}`, `${Math.round(s[key] * 100)}%`, by(-step), by(step)),
        );
      }),
      fontRow("ui_font", null, "Interface font", s.ui_font_family, DEFAULT_UI_FONT),
    ];
    return v_flex()
      .w_full()
      .gap(26)
      .child(this.layoutPicker(t, cx))
      .child(this.group(t, "Theme", [
        this.row(t, "Appearance", "Light or dark, or as your system is now.", this.appearancePicker(t)),
        this.row(t, "Dark", null, this.themePicker(t, false)),
        this.row(t, "Light", null, this.themePicker(t, true)),
      ], "For the layout you're in: each layout keeps its own light and dark theme."))
      .child(this.group(t, "Size and fonts", typography));
  }

  refreshShortcuts(cx) {
    this.shortcutDefaultsConfirm = false;
    const request = (this.shortcutRequest ?? 0) + 1;
    this.shortcutRequest = request;
    cx.spawn(async (cx) => {
      const home = appHome();
      const [keys, error] = await Promise.allSettled([
        readTextFile(`${home}/keys.json`), readTextFile(`${home}/keys.error`),
      ]);
      if (request !== this.shortcutRequest) return;
      const readError = (file, result) => `Could not read ${file}: ${String(result.reason?.message ?? result.reason)}`;
      let errorText = keys.status === "rejected" ? readError("keys.json", keys)
        : error.status === "rejected" ? readError("keys.error", error) : error.value;
      if (keys.status === "fulfilled" && keys.value === this.shortcutIgnoreErrorRaw) {
        errorText = null;
        this.shortcutIgnoreErrorRaw = null;
      }
      const previousRaw = this.shortcutRaw;
      this.shortcutRaw = keys.status === "fulfilled" ? keys.value : null;
      this.shortcutConfig = parseKeysConfig(this.shortcutRaw, errorText, {
        commands: new Set(commands().map(({ name }) => name)), validateKeysText, normalizeKeyChord,
      });
      this.shortcutDefaultsConfirm = false;
      if ((previousRaw !== undefined && this.shortcutRaw !== previousRaw) || this.shortcutConfig?.locked) this.shortcutConflict = null;
      if (this.shortcutConfig?.locked && this.shortcutCapturing) this.stopShortcutCapture(cx);
      if (this.shortcutConfig && !this.shortcutConfig.locked) {
        const live = new Set(this.shortcutConfig.entries.map((entry) => `${entry.scope}:${entry.keys}`));
        for (const key of Object.keys(this.shortcutEdits)) {
          if (key === "new:" || live.has(key)) continue;
          if (this.shortcutCapturing === key) this.stopShortcutCapture(cx);
          delete this.shortcutEdits[key];
          this.shortcutConflict = null;
          notify({ title: "Edited shortcut removed", body: "That binding was removed from keys.json.", level: "info" });
        }
      }
      cx.notify();
    });
  }

  shortcutWrite(next, cx, title = "Shortcuts not saved", allowLocked = false, requireOk = false, onSuccess) {
    if (this.shortcutSaving) return;
    this.stopShortcutCapture(cx);
    this.shortcutDefaultsConfirm = false;
    if ((!allowLocked && this.shortcutConfig?.locked) || this.shortcutRaw === undefined) {
      notify({ title: "Shortcuts locked", body: "Load shortcuts before editing.", level: "error" });
      return;
    }
    if (typeof validateKeysText !== "function") {
      notify({ title: "Shortcuts locked", body: "The native shortcut validator is unavailable.", level: "error" });
      return;
    }
    try {
      const result = validateKeysText(next);
      if (!(requireOk ? result?.ok : result?.loadable)) throw new Error(result?.error || "The native validator rejected this file");
    } catch (error) {
      notify({ title: "Invalid shortcuts", body: String(error?.message ?? error), level: "error" });
      return;
    }
    const expected = this.shortcutRaw;
    this.shortcutSaving = true;
    cx.spawn(async (cx) => {
      try {
        await writeTextFile(`${appHome()}/keys.json`, next, expected);
        this.shortcutRaw = next;
        this.shortcutConflict = null;
        if (allowLocked) this.shortcutIgnoreErrorRaw = next;
        onSuccess?.();
        this.refreshShortcuts(cx);
      } catch (error) {
        notify({ title, body: `${String(error?.message ?? error)} Reload shortcuts before trying again.`, level: "error" });
        this.refreshShortcuts(cx);
      } finally {
        this.shortcutSaving = false;
      }
      cx.notify();
    });
  }

  shortcutChangeResult(next, scope, keys, previousErrors) {
    let result;
    try { result = validateKeysText(next); }
    catch (error) { return { error: String(error?.message ?? error) }; }
    const target = result?.entries?.find((entry) => entry.section === scope && entry.keys === keys);
    const errors = result?.entries?.filter((entry) => entry.error).length ?? Number.POSITIVE_INFINITY;
    if (!result?.loadable || !target || target.error || errors > previousErrors) {
      return { error: target?.error || result?.error || "Invalid shortcut" };
    }
    return { result };
  }

  saveShortcut(entry, keys, action, cx) {
    if (this.shortcutSaving) return;
    this.stopShortcutCapture(cx);
    if (this.shortcutConfig?.locked || this.shortcutRaw === undefined) {
      notify({ title: "Shortcuts locked", body: "The native shortcut validator is unavailable.", level: "error" });
      return;
    }
    const chord = normalizeKeyChord(keys);
    const conflicts = findChordConflicts(this.shortcutConfig.entries, entry.scope, chord.normalized, entry.isNew ? undefined : entry.keys);
    if (conflicts.length) {
      this.shortcutConflict = { entry, keys, action, conflicts };
      notify({ title: "Shortcut already used", body: `Choose Replace to remove ${conflicts.map((item) => item.keys).join(", ")}.`, level: "error" });
      cx.notify();
      return;
    }
    let next;
    try { next = patchKeysText(this.shortcutRaw, { scope: entry.scope, oldKeys: entry.isNew ? undefined : entry.keys, keys, action }, normalizeKeyChord); }
    catch (error) { notify({ title: "Invalid shortcut", body: String(error?.message ?? error), level: "error" }); return; }
    const previousErrors = this.shortcutConfig.entries.filter((item) => item.issue).length;
    const validation = this.shortcutChangeResult(next, entry.scope, keys, previousErrors);
    if (validation.error) {
      notify({ title: "Invalid shortcut", body: validation.error, level: "error" });
      return;
    }
    this.shortcutConflict = null;
    const draftKey = `${entry.isNew ? "new" : entry.scope}:${entry.keys}`;
    this.shortcutWrite(next, cx, "Shortcuts not saved", false, false, () => {
      delete this.shortcutEdits[draftKey];
      if (entry.isNew) this.shortcutNew = false;
    });
  }

  replaceShortcut(cx) {
    const conflict = this.shortcutConflict;
    if (this.shortcutSaving || this.shortcutConfig?.locked || !conflict || this.shortcutRaw === undefined) return;
    let next;
    try {
      next = this.shortcutRaw;
      for (const old of conflict.conflicts) next = patchKeysText(next, { scope: old.scope, oldKeys: old.keys, keys: old.keys, remove: true }, normalizeKeyChord);
      next = patchKeysText(next, { scope: conflict.entry.scope, oldKeys: conflict.entry.isNew ? undefined : conflict.entry.keys, keys: conflict.keys, action: conflict.action }, normalizeKeyChord);
    } catch (error) { notify({ title: "Cannot replace shortcut", body: String(error?.message ?? error), level: "error" }); return; }
    const previousErrors = this.shortcutConfig.entries.filter((item) => item.issue).length;
    const validation = this.shortcutChangeResult(next, conflict.entry.scope, conflict.keys, previousErrors);
    if (validation.error) {
      notify({ title: "Cannot replace shortcut", body: validation.error, level: "error" });
      return;
    }
    const draftKey = `${conflict.entry.isNew ? "new" : conflict.entry.scope}:${conflict.entry.keys}`;
    this.shortcutWrite(next, cx, "Shortcuts not saved", false, false, () => {
      delete this.shortcutEdits[draftKey];
      if (conflict.entry.isNew) this.shortcutNew = false;
      this.shortcutConflict = null;
    });
  }

  removeShortcut(entry, cx) {
    if (this.shortcutSaving || this.shortcutConfig?.locked || entry.locked) return;
    try {
      this.shortcutWrite(patchKeysText(this.shortcutRaw, { scope: entry.scope, oldKeys: entry.keys, keys: entry.keys, remove: true }, normalizeKeyChord), cx, "Shortcuts not saved", false, false, () => {
        delete this.shortcutEdits[`${entry.scope}:${entry.keys}`];
      });
    }
    catch (error) { notify({ title: "Cannot remove shortcut", body: String(error?.message ?? error), level: "error" }); }
  }

  shortcutDraftIssue(entry, draft) {
    if (this.shortcutConfig?.locked || this.shortcutRaw === undefined) return "Shortcut validation unavailable";
    let action = draft.action;
    try {
      if (action.trim().startsWith("{")) action = JSON.parse(action);
    } catch (error) {
      return `Invalid action: ${String(error?.message ?? error)}`;
    }
    try {
      const next = patchKeysText(this.shortcutRaw, { scope: draft.scope, oldKeys: entry.isNew ? undefined : entry.keys, keys: draft.keys, action }, normalizeKeyChord);
      const previousErrors = this.shortcutConfig.entries.filter((item) => item.issue).length;
      return this.shortcutChangeResult(next, draft.scope, draft.keys, previousErrors).error ?? null;
    } catch (error) {
      return String(error?.message ?? error);
    }
  }

  shortcutDraftConflict(entry, draft, normalized) {
    const conflicts = findChordConflicts(this.shortcutConfig.entries, draft.scope, normalized, entry.isNew ? undefined : entry.keys);
    if (!conflicts.length) return null;
    const summary = conflicts.map((item) => item.actionInfo?.command ? `${item.keys} (${item.actionInfo.command})` : item.keys).join(", ");
    return { conflicts, message: `Conflicts with ${summary} in ${draft.scope}` };
  }

  replaceDraftShortcut(entry, draft, cx) {
    if (this.shortcutSaving || this.shortcutConfig?.locked || this.shortcutRaw === undefined) return;
    this.stopShortcutCapture(cx);
    let action = draft.action;
    try { if (action.trim().startsWith("{")) action = JSON.parse(action); }
    catch (error) { notify({ title: "Invalid action", body: String(error), level: "error" }); return; }
    const targetEntry = { ...entry, scope: draft.scope };
    const chord = normalizeKeyChord(draft.keys);
    const conflicts = findChordConflicts(this.shortcutConfig.entries, draft.scope, chord.normalized, entry.isNew ? undefined : entry.keys);
    if (!conflicts.length) {
      this.saveShortcut(targetEntry, draft.keys, action, cx);
      return;
    }
    this.shortcutConflict = { entry: targetEntry, keys: draft.keys, action, conflicts };
    this.replaceShortcut(cx);
  }

  stopShortcutCapture(cx, notifyBackend = true) {
    const active = this.shortcutCapturing !== null;
    this.shortcutCaptureSeq = (this.shortcutCaptureSeq ?? 0) + 1;
    this.shortcutCapturing = null;
    if (notifyBackend && active && typeof cancelKeystrokeCapture === "function") {
      cancelKeystrokeCapture();
    }
    if (active) cx?.notify();
  }

  startShortcutCapture(entry, key, cx) {
    if (this.shortcutSaving || this.shortcutConfig?.locked) return;
    if (this.shortcutCapturing === key) {
      this.stopShortcutCapture(cx);
      return;
    }
    if (typeof captureKeystroke !== "function") {
      notify({ title: "Key recording unavailable", body: "Type the shortcut directly instead.", level: "info" });
      return;
    }
    this.stopShortcutCapture(cx);
    this.shortcutDefaultsConfirm = false;
    this.shortcutCapturing = key;
    const seq = ++this.shortcutCaptureSeq;
    this.handle?.focus?.();
    cx.notify();
    cx.spawn(async (cx) => {
      let captured = null;
      try {
        captured = await captureKeystroke();
      } catch {
        captured = null;
      }
      if (seq !== this.shortcutCaptureSeq) return;
      this.shortcutCapturing = null;
      const draft = this.shortcutEdits[key];
      if (typeof captured === "string" && captured && draft?.keysInput) {
        draft.keys = captured;
        draft.keysInput.set_value(captured);
        this.shortcutConflict = null;
        draft.refreshIssue();
      }
      cx.notify();
    });
  }

  startShortcutSearchCapture(cx) {
    if (this.shortcutCapturing === "search") {
      this.stopShortcutCapture(cx);
      return;
    }
    if (typeof captureKeystroke !== "function") {
      notify({ title: "Key search unavailable", body: "Type the shortcut in the search box instead.", level: "info" });
      return;
    }
    this.stopShortcutCapture(cx);
    this.shortcutCapturing = "search";
    const seq = ++this.shortcutCaptureSeq;
    this.handle?.focus?.();
    cx.notify();
    cx.spawn(async (cx) => {
      let captured = null;
      try {
        captured = await captureKeystroke();
      } catch {
        captured = null;
      }
      if (seq !== this.shortcutCaptureSeq) return;
      this.shortcutCapturing = null;
      if (typeof captured === "string" && captured) {
        this.shortcutInput.set_value(captured);
        this.shortcutScope = "All";
      }
      cx.notify();
    });
  }

  openShortcutEditor(entry, cx) {
    const key = `${entry.isNew ? "new" : entry.scope}:${entry.keys}`;
    if (this.shortcutEdits[key]?.keysInput) return;
    const action = typeof entry.rawAction === "string" ? entry.rawAction : JSON.stringify(entry.rawAction);
    this.shortcutDefaultsConfirm = false;
    const draft = this.shortcutEdits[key] = {
      scope: entry.scope,
      keys: entry.keys,
      label: entry.label,
      action,
      issue: null,
      conflict: null,
      scopeInput: entry.isNew ? InputState.new({ value: entry.scope }) : null,
      keysInput: InputState.new({ value: entry.keys }),
      actionInput: InputState.new({ value: action }),
    };
    draft.refreshIssue = () => {
      const chord = normalizeKeyChord(draft.keys);
      draft.label = chord.label;
      draft.issue = this.shortcutDraftIssue(entry, draft);
      draft.conflict = this.shortcutDraftConflict(entry, draft, chord.normalized);
    };
    const stopCapture = (_event, cx) => { if (this.shortcutCapturing) this.stopShortcutCapture(cx); };
    draft.keysInput.on("focus", stopCapture);
    draft.actionInput.on("focus", stopCapture);
    draft.scopeInput?.on("focus", stopCapture);
    draft.keysInput.on("change", (_event, cx) => { draft.keys = draft.keysInput.value(); this.shortcutConflict = null; draft.refreshIssue(); cx.notify(); });
    draft.actionInput.on("change", (_event, cx) => { draft.action = draft.actionInput.value(); this.shortcutConflict = null; draft.refreshIssue(); cx.notify(); });
    draft.scopeInput?.on("change", (_event, cx) => { draft.scope = draft.scopeInput.value(); this.shortcutConflict = null; draft.refreshIssue(); cx.notify(); });
    draft.submit = (_event, cx) => {
      if (this.shortcutCapturing === key) this.stopShortcutCapture(cx);
      let action = draft.action;
      try { if (action.trim().startsWith("{")) action = JSON.parse(action); } catch (error) { notify({ title: "Invalid action", body: String(error), level: "error" }); return; }
      this.saveShortcut({ ...entry, scope: draft.scope }, draft.keys, action, cx);
    };
    draft.keysInput.on("submit", draft.submit);
    draft.actionInput.on("submit", draft.submit);
    draft.scopeInput?.on("submit", draft.submit);
    this.shortcutConflict = null;
    cx.notify();
  }

  shortcutEditor(t, entry) {
    const key = `${entry.isNew ? "new" : entry.scope}:${entry.keys}`;
    const draft = this.shortcutEdits[key];
    if (!draft?.keysInput || !draft.actionInput) return null;
    const capturing = this.shortcutCapturing === key;
    const hasConflict = !draft.issue && Boolean(draft.conflict);
    const submit = draft.submit;
    const fieldLabel = (text) => div().text_size(11.5).font_medium().text_color(t.muted).child(text);
    const inputStyle = (el, active = false) => el.h(32).px(10).rounded(6).border_1()
      .border_color(active ? t.accent : t.border).bg(t.surface).text_size(13).text_color(t.foreground);
    return v_flex().id(`st-keys-editor-${entry.scope}-${entry.keys}`)
      .mx(14).mb(12).mt(2).p(12).gap(10).rounded(8).border_1().border_color(t.border).bg(t.background)
      .when(Boolean(draft.scopeInput), (el) => el.child(v_flex().gap(4)
        .child(fieldLabel("Scope"))
        .child(inputStyle(Input.new(draft.scopeInput).id("st-keys-edit-scope").w_full()))))
      .child(v_flex().gap(4)
        .child(fieldLabel("Shortcut"))
        .child(h_flex().w_full().gap(6).items_center()
          .child(inputStyle(Input.new(draft.keysInput).id("st-keys-edit-key").flex_1(), capturing))
          .child(div().id("st-keys-record-key").h(32).px(11).rounded(6).border_1()
            .border_color(capturing ? t.accent : t.border)
            .bg(capturing ? t.accent : t.raised)
            .text_size(12).font_medium()
            .text_color(capturing ? t.accent_foreground : t.foreground)
            .flex().items_center().cursor_pointer()
            .when(!capturing, (el) => el.hover((st) => st.bg(t.hover)))
            .on_click((_event, cx) => this.startShortcutCapture(entry, key, cx))
            .child(capturing ? "Stop recording" : "Record key")))
        .when(Boolean(draft.label && draft.keys !== entry.keys), (el) => el.child(div().id("st-keys-edit-label").text_size(11.5).text_color(t.muted).child(draft.label)))
        .when(capturing, (el) => el.child(div().id("st-keys-recording-hint").text_size(11.5).text_color(t.accent)
          .child("Listening for keystroke… press Esc to cancel, or click input to type."))))
      .child(v_flex().gap(4)
        .child(fieldLabel("Action"))
        .child(inputStyle(Input.new(draft.actionInput).id("st-keys-edit-action").w_full())))
      .when(Boolean(draft.issue), (el) => el.child(div().id("st-keys-edit-error").text_size(12).text_color(t.blocked).child(draft.issue)))
      .when(hasConflict, (el) => el.child(div().id("st-keys-edit-conflict").text_size(12).text_color(t.blocked).child(draft.conflict.message)))
      .child(h_flex().w_full().pt(2).gap(6).items_center().justify_end().flex_wrap()
        .child(div().id("st-keys-cancel-edit").px(10).py(5).rounded(6).cursor_pointer()
          .text_size(12.5).text_color(t.muted).hover((st) => st.bg(t.hover).text_color(t.foreground))
          .on_click((_event, cx) => {
            if (this.shortcutCapturing === key) this.stopShortcutCapture(cx);
            delete this.shortcutEdits[key];
            if (entry.isNew) this.shortcutNew = false;
            this.shortcutConflict = null;
            cx.notify();
          }).child("Cancel"))
        .child(div().id("st-keys-save-edit").px(12).py(5).rounded(6).border_1()
          .border_color(hasConflict || draft.issue ? t.border : t.accent)
          .bg(hasConflict || draft.issue ? t.raised : t.accent)
          .cursor_pointer().text_size(12.5).font_medium()
          .text_color(hasConflict || draft.issue ? t.foreground : t.accent_foreground)
          .when(hasConflict || Boolean(draft.issue), (el) => el.hover((st) => st.bg(t.hover)))
          .on_click(submit).child("Apply"))
        .when(hasConflict, (el) => el.child(div().id("st-keys-edit-replace").px(12).py(5).rounded(6).border_1()
          .border_color(t.accent).bg(t.accent).cursor_pointer().text_size(12.5).font_medium()
          .text_color(t.accent_foreground)
          .on_click((_event, cx) => this.replaceDraftShortcut(entry, draft, cx)).child("Replace"))));
  }

  resetLayoutShortcuts(activeLayout, cx) {
    if (this.shortcutConfig?.locked || this.shortcutRaw === undefined) return;
    try { this.shortcutWrite(resetLayoutOverrides(this.shortcutRaw, activeLayout), cx, "Layout shortcuts not reset"); }
    catch (error) { notify({ title: "Cannot reset layout shortcuts", body: String(error?.message ?? error), level: "error" }); }
  }

  resetDefaultShortcuts(cx) {
    if (this.shortcutSaving) return;
    if (typeof defaultKeysText !== "function") {
      notify({ title: "Defaults unavailable", body: "The native shortcut bridge is unavailable.", level: "error" });
      return;
    }
    if (!this.shortcutDefaultsConfirm) {
      this.shortcutDefaultsConfirm = true;
      cx.notify();
      return;
    }
    const next = defaultKeysText();
    if (!next) return;
    this.shortcutDefaultsConfirm = false;
    this.shortcutWrite(next, cx, "Default shortcuts not restored", true, true);
  }

  newShortcut(t, cx) {
    if (this.shortcutSaving) return;
    this.shortcutNew = true;
    this.openShortcutEditor({
      scope: "global", keys: "", rawAction: "app.help", actionInfo: { command: "app.help", type: "command" }, locked: false, isNew: true,
    }, cx);
  }

  openSection(section, cx) {
    this.stopShortcutCapture(cx);
    this.section = section;
    this.picking = null;
    this.machineEdit = null;
    this.herdConfirm = false;
    this.herdDevice = null;
    this.shortcutDefaultsConfirm = false;
    this.handle.focus();
    if (section === "keyboard") this.refreshShortcuts(cx);
    if (section === "machines") cx.spawn(async (cx) => { await this.loadMachines(); cx.notify(); });
    if (section === "hooks") cx.spawn(async (cx) => { await this.loadHooks(); cx.notify(); });
    cx.notify();
  }

  optionKey(t) {
    const choices = [
      ["auto", "Automatic"],
      ["on", "Alt"],
      ["off", "Characters"],
      ["left", "Left Option"],
      ["right", "Right Option"],
    ];
    const segments = choices.map(([value, label]) => {
      const on = (this.person.option_as_alt ?? "auto") === value;
      return div()
        .id(`st-option-${value}`)
        .px(10)
        .py(4)
        .rounded(6)
        .cursor_pointer()
        .text_size(12)
        .when(on, (el) => el.border_1().border_color(t.border).bg(t.background).font_medium().text_color(t.foreground))
        .when(!on, (el) => el.text_color(t.muted).hover((st) => st.text_color(t.foreground)))
        .on_click((_e, cx) => this.change((p) => { p.option_as_alt = value; }, cx))
        .child(label);
    });
    return v_flex().w_full().gap(6)
      .child(h_flex().w_full().items_center().justify_between().gap(10).flex_wrap()
        .child(v_flex().gap(2)
          .child(div().text_size(13).font_semibold().text_color(t.foreground).child("Option key"))
          .child(div().text_size(11.5).text_color(t.dim).child("Use Option for terminal shortcuts or accented characters.")))
        .child(h_flex().p(3).gap(2).flex_wrap().items_center().rounded(8).border_1().border_color(t.border).bg(t.surface).children(segments)));
  }

  shortcutRow(t, entry) {
    const status = [entry.scope, SHORTCUT_TYPES[entry.actionInfo.type]].join(" · ");
    const key = `${entry.scope}:${entry.keys}`;
    const editing = Boolean(this.shortcutEdits[key]);
    const editable = !entry.locked && !this.shortcutConfig?.locked;
    const keycap = div()
      .px(8)
      .py(3)
      .rounded(6)
      .border_1()
      .border_color(editing ? t.accent : t.border)
      .bg(t.background)
      .text_size(12)
      .font_medium()
      .text_color(t.foreground)
      .whitespace_nowrap()
      .when(editable, (el) => el.cursor_pointer().hover((st) => st.border_color(t.muted)).on_click((_event, cx) => this.openShortcutEditor(entry, cx)))
      .child(entry.label);

    return h_flex()
      .w_full()
      .min_h(48)
      .px(14)
      .py(9)
      .gap(12)
      .items_center()
      .hover((st) => st.bg(t.hover))
      .child(
        v_flex()
          .flex_1()
          .min_w(0)
          .gap(2)
          .child(
            h_flex()
              .items_center()
              .gap(8)
              .flex_wrap()
              .child(div().text_size(13).font_medium().text_color(t.foreground).child(entry.actionInfo.command || entry.summary))
              .when(Boolean(entry.actionInfo.command && entry.detail), (el) => el.child(div().text_size(12).text_color(t.muted).child(entry.detail))),
          )
          .child(div().text_size(11.5).text_color(t.dim).child(status))
          .children([entry.overrideText, entry.focusOverrideText].filter(Boolean).map((label) => div().text_size(11.5).text_color(t.muted).child(label)))
          .when(Boolean(entry.issue), (el) => el.child(div().text_size(11.5).text_color(t.blocked).child(`Issue · ${entry.issue.message}`))),
      )
      .child(h_flex().w(122).flex_none().justify_end().items_center().child(keycap))
      .child(
        h_flex()
          .w(104)
          .flex_none()
          .justify_end()
          .items_center()
          .gap(2)
          .when(editable, (el) => el
            .child(div().id(`st-keys-edit-${entry.scope}-${entry.keys}`).px(8).py(4).rounded(6).cursor_pointer()
              .text_size(12).text_color(editing ? t.foreground : t.muted)
              .bg(editing ? t.raised : "#00000000")
              .hover((st) => st.bg(t.hover).text_color(t.foreground))
              .on_click((_event, cx) => this.openShortcutEditor(entry, cx))
              .child("Edit"))
            .child(div().id(`st-keys-remove-${entry.scope}-${entry.keys}`).px(8).py(4).rounded(6).cursor_pointer()
              .text_size(12).text_color(t.dim)
              .hover((st) => st.bg(t.hover).text_color(t.blocked))
              .on_click((_event, cx) => this.removeShortcut(entry, cx))
              .child("Remove")))
          .when(entry.locked, (el) => el.child(div().px(6).text_size(11.5).text_color(t.dim).child("Locked"))),
      );
  }

  keyboard(t) {
    const mac = window()?.platform === "macos";
    const page = v_flex().w_full().gap(16).when(mac, (el) => el.child(this.optionKey(t)));
    const config = this.shortcutConfig;
    if (!config) return page.child(this.caption(t, "Loading shortcuts…"));

    const activeLayout = shared("layout") ?? "main";
    const entries = diagnoseLayoutBindings(computeOverrides(config.entries, activeLayout), layout(), activeLayout);
    const pills = buildScopePills(entries);
    const scope = pills.includes(this.shortcutScope) ? this.shortcutScope : "All";
    const matches = filterShortcuts(entries, this.shortcutInput.value(), scope, normalizeKeyChord);
    const layoutIssues = entries.filter((entry) => entry.issue?.layout).length;
    const hasActiveLayoutOverrides = config.entries.some((entry) => entry.scope === `layout:${activeLayout}`);
    const select = (selection) => (_event, cx) => { this.shortcutScope = selection; cx.notify(); };

    const index = collectLayoutIndex(layout());
    const repair = (entry, candidate) => (_event, cx) => {
      const command = entry.actionInfo.command;
      let action;
      if (candidate.type === "terminal") action = "terminal";
      else if (command === "layout.select") {
        action = entry.actionInfo.type === "object"
          ? { ...entry.rawAction, args: { ...entry.rawAction.args, stack: candidate.stack, child: candidate.child } }
          : { command, args: { stack: candidate.stack, child: candidate.child } };
      } else if (entry.actionInfo.type === "object") {
        action = { ...entry.rawAction, args: { ...entry.rawAction.args, id: candidate.id } };
      } else {
        action = `${command}:${candidate.id}`;
      }
      const targetScope = entry.scope === "global" ? `layout:${shared("layout") ?? activeLayout}` : entry.scope;
      const oldKeys = entry.scope === "global" ? undefined : entry.keys;
      this.saveShortcut({ ...entry, scope: targetScope, keys: oldKeys }, entry.keys, action, cx);
    };
    const query = this.shortcutInput.value();
    const searchingByKey = this.shortcutCapturing === "search";
    const tableHeader = h_flex()
      .w_full()
      .px(14)
      .py(7)
      .gap(12)
      .items_center()
      .bg(t.raised)
      .rounded_t(10)
      .child(div().flex_1().min_w(0).text_size(11.5).font_medium().text_color(t.dim).child("Command"))
      .child(div().w(122).flex_none().flex().justify_end().text_size(11.5).font_medium().text_color(t.dim).child("Shortcut"))
      .child(div().w(104).flex_none().flex().justify_end().text_size(11.5).font_medium().text_color(t.dim).child("Actions"));

    return page.child(v_flex().w_full().gap(10)
      .child(h_flex().w_full().items_center().justify_between().gap(8).flex_wrap()
        .child(this.heading(t, "Shortcuts", matches.length).pb(0))
        .child(h_flex().items_center().gap(4).flex_wrap()
          .when(!config.locked && hasActiveLayoutOverrides, (el) => el.child(div().id("st-keys-reset-layout")
            .px(8).py(4).rounded(6).cursor_pointer().text_size(12).text_color(t.muted)
            .hover((st) => st.bg(t.hover).text_color(t.foreground))
            .on_click((_event, cx) => this.resetLayoutShortcuts(activeLayout, cx))
            .child("Reset layout overrides")))
          .child(div().id("st-keys-reset-defaults")
            .px(8).py(4).rounded(6).cursor_pointer().text_size(12)
            .when(this.shortcutDefaultsConfirm, (el) => el.border_1().border_color(t.blocked).bg(t.raised).font_medium().text_color(t.blocked))
            .when(!this.shortcutDefaultsConfirm, (el) => el.text_color(t.muted).hover((st) => st.bg(t.hover).text_color(t.foreground)))
            .on_click((_event, cx) => this.resetDefaultShortcuts(cx))
            .child(this.shortcutDefaultsConfirm ? "Confirm restore defaults" : "Restore platform defaults"))
          .when(!config.locked, (el) => el.child(div().id("st-keys-add")
            .px(10).py(4).rounded(6).border_1().border_color(t.border).bg(t.raised)
            .cursor_pointer().text_size(12).font_medium().text_color(t.foreground)
            .hover((st) => st.bg(t.hover))
            .on_click((_event, cx) => this.newShortcut(t, cx))
            .child("Add shortcut")))))
      .child(v_flex().id("st-keys-search").gap(5)
        .child(h_flex().w_full().h(36).pl(10).pr(5).gap(8).items_center().rounded(8).border_1()
          .border_color(searchingByKey || this.shortcutSearchFocused ? t.accent : t.border)
          .bg(t.background)
          .child(svg("mods/workspace-chrome/search.svg").size(14).flex_none().text_color(t.dim))
          .child(Input.new(this.shortcutInput).flex_1().h_full().text_size(13).text_color(t.foreground))
          .when(Boolean(query), (el) => el.child(div().id("st-keys-search-clear").px(6).py(2).rounded(4).text_size(12).text_color(t.muted)
            .cursor_pointer().hover((st) => st.bg(t.hover).text_color(t.foreground))
            .on_click((_event, cx) => { this.shortcutInput.set_value(""); cx.notify(); }).child("×")))
          .child(div().id("st-keys-search-record").px(9).py(4).rounded(6).cursor_pointer().text_size(12).font_medium()
            .when(searchingByKey, (el) => el.bg(t.accent).text_color(t.accent_foreground))
            .when(!searchingByKey, (el) => el.bg(t.surface).border_1().border_color(t.border).text_color(t.muted).hover((st) => st.bg(t.hover).text_color(t.foreground)))
            .on_click((_event, cx) => this.startShortcutSearchCapture(cx))
            .child(searchingByKey ? "Listening…" : "Search by key")))
        .when(searchingByKey, (el) => el.child(div().id("st-keys-search-hint").text_size(11.5).text_color(t.accent)
          .child("Press any shortcut to filter… (Esc to cancel)"))))
      .child(h_flex().w_full().p(3).gap(2).flex_wrap().items_center().rounded(8).border_1().border_color(t.border).bg(t.surface)
        .children(pills.map((pill) => {
          const active = pill === scope;
          const isIssues = pill === "Issues";
          return div()
            .id(`st-keys-scope-${pill.toLowerCase()}`)
            .px(10)
            .py(4)
            .rounded(6)
            .cursor_pointer()
            .text_size(12)
            .when(active, (el) => el.border_1().border_color(t.border).bg(t.background).font_medium().text_color(isIssues ? t.blocked : t.foreground))
            .when(!active, (el) => el.text_color(isIssues ? t.blocked : t.muted).hover((st) => st.text_color(t.foreground)))
            .on_click(select(pill))
            .child(pill);
        })))
      .when(Boolean(this.shortcutConflict), (el) => el.child(h_flex().id("st-keys-conflict").gap(8).px(12).py(9).items_center().justify_between().flex_wrap()
        .rounded(8).border_1().border_color(t.blocked).bg(t.raised)
        .child(div().text_size(12.5).text_color(t.foreground).child(`Shortcut ${this.shortcutConflict.keys} conflicts with ${this.shortcutConflict.conflicts.map((item) => item.keys).join(", ")}`))
        .child(h_flex().gap(6).items_center()
          .child(div().id("st-keys-conflict-cancel").px(9).py(4).rounded(6).cursor_pointer().text_size(12).text_color(t.muted)
            .hover((st) => st.bg(t.hover).text_color(t.foreground))
            .on_click((_event, cx) => { this.shortcutConflict = null; cx.notify(); }).child("Cancel"))
          .child(div().id("st-keys-conflict-replace").px(10).py(4).rounded(6).cursor_pointer().text_size(12).font_medium()
            .bg(t.accent).text_color(t.accent_foreground)
            .on_click((_event, cx) => this.replaceShortcut(cx)).child("Replace")))))
      .when(config.locked, (el) => el.child(v_flex().id("st-keys-error").gap(6).p(12).rounded(8).border_1().border_color(t.blocked).bg(t.raised)
        .child(div().text_size(13).font_semibold().text_color(t.blocked).child("Shortcuts locked · Fix keys.json or restore platform defaults"))
        .child(div().text_size(12).text_color(t.foreground).child(config.error))
        .child(h_flex().child(this.button(t, "st-keys-reload", "Reload shortcuts", (_event, cx) => this.refreshShortcuts(cx))))))
      .when(layoutIssues > 0, (el) => el.child(h_flex().id("st-keys-issues-banner").gap(8).px(12).py(9).items_center().justify_between().flex_wrap()
        .rounded(8).border_1().border_color(t.border).bg(t.raised)
        .child(div().text_size(12.5).text_color(t.foreground).child(`${layoutIssues} layout binding ${layoutIssues === 1 ? "issue" : "issues"} · ${activeLayout}`))
        .child(div().id("st-keys-show-issues").px(10).py(4).rounded(6).border_1().border_color(t.border).bg(t.background)
          .cursor_pointer().text_size(12).font_medium().text_color(t.blocked)
          .hover((st) => st.bg(t.hover))
          .on_click(select("Issues")).child("Show issues"))))
      .when(this.shortcutNew && !config.locked, (el) => el.child(this.shortcutEditor(t, {
        scope: "global", keys: "", rawAction: "app.help", actionInfo: { command: "app.help", type: "command" }, locked: false, isNew: true,
      })))
      .child(matches.length ? this.card(t, [
        tableHeader,
        ...matches.map((entry) => {
          const row = this.shortcutRow(t, entry);
          const editor = !config.locked && this.shortcutEdits[`${entry.scope}:${entry.keys}`] ? this.shortcutEditor(t, entry) : null;
          if (!entry.issue?.layout || entry.locked || config.locked) return editor ? v_flex().child(row).child(editor) : row;
          const repairCandidates = entry.actionInfo.command === "layout.select"
            ? [
              ...index.stacks.flatMap((stack) => (index.children[stack] ?? []).map((child) => ({
                type: "layout-select", key: `select-${stack}-${child}`, label: `${stack} → ${child}`, stack, child,
              }))),
              { type: "terminal", key: "terminal", label: "terminal" },
            ]
            : [...index.nodes.map((id) => ({ type: "node", key: `node-${id}`, label: id, id })), { type: "terminal", key: "terminal", label: "terminal" }];
          const repairBar = h_flex().w_full().gap(5).px(14).pb(10).items_center().flex_wrap()
            .child(div().text_size(11.5).text_color(t.dim).mr(2).child(`Bind in layout:${activeLayout}:`))
            .children(repairCandidates.map((candidate) => div()
              .id(`st-keys-fix-${entry.keys}-${candidate.key}-${entry.scope}`)
              .px(8).py(3).rounded(6).border_1().border_color(t.border).bg(t.background)
              .cursor_pointer().text_size(11.5).text_color(t.foreground)
              .hover((st) => st.bg(t.hover).border_color(t.muted))
              .on_click(repair(entry, candidate))
              .child(candidate.label)));
          return v_flex().child(row).child(repairBar).when(Boolean(editor), (el) => el.child(editor));
        }),
      ]) : this.caption(t, "No shortcuts match.")));
  }

  // Machines -------------------------------------------------------------

  async loadMachines() {
    if (this.machineLoading) return;
    this.machineLoading = true;
    const herd = herdCommand(["network", "status"]).catch(error => ({ error }));
    if (window()?.platform === "windows") {
      try {
        const w = await exec("wsl.exe", ["--list", "--quiet"]);
        if (w.code !== 0) throw new Error(w.stderr || w.stdout || `wsl.exe exited with ${w.code}`);
        this.wslListError = null;
        this.wslDistros = w.stdout
          .split(/\r?\n/)
          .map((s) => s.replace(/\0/g, "").trim())
          .filter((s, i, all) => s && !["docker-desktop", "docker-desktop-data"].includes(s.toLowerCase()) && all.findIndex((d) => d.toLowerCase() === s.toLowerCase()) === i);
      } catch (e) { this.wslListError = `Couldn't list WSL distros: ${String(e)}`; }
    }
    try {
      const r = await hc(["machine", "ls", "--json"]);
      if (r.code !== 0) throw new Error(r.stderr || r.stdout || "Couldn't read machines.");
      const list = JSON.parse(r.stdout).machines;
      if (!Array.isArray(list)) throw new Error("Couldn't read machines.");
      this.machineList = list;
      this.machineError = null;
    } catch (e) {
      this.machineError = String(e);
    } finally {
      this.herd = await herd;
      this.machineLoading = false;
    }
  }

  machineAction(machine, action, cx, name) {
    if (this.machineBusy[machine]) return;
    if (action === "rename" && (!name?.trim() || name.trim() === machine)) return;
    this.machineBusy[machine] = action;
    delete this.machineResults[machine];
    this.machineEdit = null;
    this.handle.focus();
    cx.notify();
    cx.spawn(async (cx) => {
      try {
        const args = ["machine", action, machine];
        if (action === "rename") args.push(name.trim());
        const r = await hc(args);
        let payload = null;
        try { payload = JSON.parse(r.stdout || r.stderr); } catch {}
        if (r.code !== 0) throw new Error(payload?.error?.message || (r.stderr || r.stdout || "It didn't work.").trim());
        const message = action === "update"
          ? `Updated ${machine}${payload?.version ? ` to hc ${payload.version}` : ""}; its terminals kept running.`
          : action === "rename" ? `Renamed ${machine} to ${name.trim()}.` : `Removed ${machine}; its terminals keep running there.`;
        if (action === "update") this.machineResults[machine] = { message, ok: true };
        else this.machineNotice = message;
      } catch (e) {
        this.machineResults[machine] = { message: String(e), ok: false };
      } finally {
        delete this.machineBusy[machine];
      }
      await this.loadMachines();
      cx.notify();
    });
  }

  olderCore(remote, local) {
    const parse = (v) => /^(\d+)\.(\d+)\.(\d+)(?:-([^+]+))?(?:\+.*)?$/.exec(v ?? "");
    const a = parse(remote), b = parse(local);
    if (!a || !b) return false;
    for (let i = 1; i <= 3; i++) {
      if (+a[i] !== +b[i]) return +a[i] < +b[i];
    }
    if (!a[4] || !b[4]) return Boolean(a[4] && !b[4]);
    const x = a[4].split("."), y = b[4].split(".");
    for (let i = 0; i < Math.max(x.length, y.length); i++) {
      if (x[i] === y[i]) continue;
      if (x[i] === undefined || y[i] === undefined) return x[i] === undefined;
      const xn = /^\d+$/.test(x[i]), yn = /^\d+$/.test(y[i]);
      return xn && yn ? +x[i] < +y[i] : xn !== yn ? xn : x[i] < y[i];
    }
    return false;
  }

  machineRow(t, m, localVersion) {
    const busy = this.machineBusy[m.name];
    const edit = this.machineEdit?.machine === m.name ? this.machineEdit : null;
    const state = String(m.state ?? "unknown").replace(/[_-]/g, " ");
    const color = ["connected", "online"].includes(m.state) ? t.ansi2 : ["connecting", "reconnecting"].includes(m.state) ? t.working : t.blocked;
    const result = this.machineResults[m.name];
    const members = this.herd?.members ?? [];
    const shadow = m.shadows_network && members.find(member => member.name === m.shadows_network);
    const controls = h_flex().max_w_full().flex_wrap().gap(6).items_center();
    if (busy) controls.child(svg("mods/workspace-chrome/spinner.svg").size(12).text_color(t.working).spin(900)).child(div().text_size(12).text_color(t.muted).child(busy === "update" ? "Updating…" : busy === "rename" ? "Renaming…" : "Removing…"));
    else {
      if (shadow) {
        if (!this.herdBusy) controls.child(this.button(t, `st-switch-${m.name}`, "Switch to herd", (_e, cx) => {
          this.herdAction(["machine", "rm", "--ssh", m.name], cx);
        }));
      } else if (this.herd?.admin && !members.some(member => member.name === m.name)) {
        controls.child(this.button(t, `st-add-herd-${m.name}`, "Add to herd", () => openHerd("invite", {
          name: m.name, target: m.target, existing: true,
        })));
      }
      if (this.olderCore(m.version, localVersion)) controls.child(this.button(t, `st-m-update-${m.name}`, "Update", (_e, cx) => this.machineAction(m.name, "update", cx)));
      for (const [action, label] of [["rename", "Rename"], ["rm", "Remove"]]) {
        if (action === "rm" && shadow) continue;
        controls.child(this.button(t, `st-m-${action}-${m.name}`, label, (_e, cx) => {
          this.machineEdit = { machine: m.name, action, name: m.name };
          if (action === "rename") {
            this.renameInput.set_value(m.name);
            this.renameInput.set_selected_range({ start: 0, end: encodeURIComponent(m.name).replace(/%[0-9A-F]{2}/g, "_").length });
            this.renameFocused = true;
            this.renameInput.focus();
          }
          cx.notify();
        }));
      }
    }
    const row = v_flex().w_full().min_h(52).px(16).py(12).gap(8)
      .child(h_flex().gap(10).items_center().flex_wrap()
        .child(div().w(7).h(7).flex_none().rounded(4).bg(color))
        .child(v_flex().flex_grow(1).flex_basis(130).min_w(0).gap(3)
          .child(div().text_size(13.5).text_color(t.foreground).child(m.name))
          .child(div().text_size(12).line_height("17px").text_color(t.muted).child(`SSH · ${m.target ?? ""}${shadow ? " · Also in your herd" : ""} · ${state} · ${m.version ? `hc ${m.version}` : "hc version unknown"}`)))
        .when(m.keeps_running_after_logout === false, el => el.child(div().id(`st-m-logout-${m.name}`)
          .text_color(t.blocked).cursor_pointer().tooltip("Agents stop when you disconnect. Click for the fix.")
          .on_click(() => openHerd("ssh")).child("⚠")))
        .child(controls.flex_none()));
    if (m.state === "needs_login") {
      const command = `hc machine login ${m.name}`;
      row.child(v_flex().gap(5)
        .child(div().text_size(12.5).text_color(t.blocked).child("needs a login: run"))
        .child(h_flex().gap(8).items_center()
          .child(div().flex_1().min_w(0).text_size(12.5).text_color(t.foreground).child(command))
          .child(this.button(t, `st-m-login-copy-${m.name}`, this.copiedLogin === command ? "Copied" : "Copy", (_e, cx) => {
            cx.write_to_clipboard(command);
            this.copiedLogin = command;
            cx.notify();
          }))));
    }
    if (busy === "update") row.child(div().text_size(12.5).text_color(t.dim).child("Copying this computer's herdr-core. Its terminals keep running."));
    if (edit && !busy) {
      const cancel = this.button(t, `st-m-cancel-${m.name}`, "Cancel", (_e, cx) => { this.machineEdit = null; this.handle.focus(); cx.notify(); });
      if (edit.action === "rm") row.child(v_flex().gap(8)
        .child(div().text_size(12.5).text_color(t.muted).child(`Remove ${m.name}? Its terminals keep running there.`))
        .child(h_flex().gap(6).child(cancel).child(this.button(t, `st-m-confirm-${m.name}`, "Remove machine", (_e, cx) => this.machineAction(m.name, "rm", cx)))));
      else row.child(v_flex().gap(6)
        .child(div().text_size(12).text_color(t.dim).child("New name (addresses using the old name stop working)"))
        .child(h_flex().gap(6).items_center()
          .child(Input.new(this.renameInput).flex_1().min_w(0).h(32).px(10).rounded(7).border_1().border_color(this.renameFocused ? t.accent : t.border).bg(t.background).text_size(13).text_color(t.foreground))
          .child(cancel).child(this.button(t, `st-m-save-${m.name}`, "Save", (_e, cx) => this.machineAction(m.name, "rename", cx, edit.name)))));
    }
    if (result) row.child(div().text_size(12.5).text_color(result.ok ? t.ansi2 : t.blocked).child(result.message));
    return row;
  }

  selectWsl(value, cx) {
    const now = this.person.wsl ?? null;
    this.picking = null;
    this.handle.focus();
    if (now === value) {
      cx.notify();
      return;
    }
    // Saved at once: the next start applies it, and Setup installs hc or offers a retry there.
    this.change((p) => {
      if (value === null) delete p.wsl;
      else p.wsl = value;
    }, cx);
  }

  wslButton(t) {
    const open = this.picking === "wsl";
    const label = this.person.wsl ? `${this.person.wsl} (WSL)` : "Windows";
    const trigger = h_flex()
      .id("st-wsl-button")
      .min_w(140)
      .px(12)
      .py(5)
      .gap(8)
      .items_center()
      .justify_between()
      .rounded(7)
      .border_1()
      .border_color(open ? t.accent : t.border)
      .bg(t.raised)
      .cursor_pointer()
      .hover((s) => s.bg(t.hover))
      .child(div().text_size(13).text_color(t.foreground).child(label))
      .child(svg("mods/workspace-chrome/chevron-down.svg").size(12).text_color(t.muted));
    trigger.on_click((_e, cx) => {
      this.picking = open ? null : "wsl";
      if (open) this.handle.focus();
      cx.notify();
    });
    return Popup.new("st-wsl-popover", trigger)
      .when(open, (el) => el.content(this.wslList(t)));
  }

  wslList(t) {
    const now = this.person.wsl ?? null;
    const distros = [...this.wslDistros];
    if (now && !distros.includes(now)) distros.unshift(now);
    const choices = [[null, "Windows"], ...distros.map((d) => [d, `${d} (WSL)`])];
    return v_flex()
      .id("st-wsl-list")
      .min_w(140)
      .mt(4)
      .p(4)
      .rounded(8)
      .border_1()
      .border_color(t.border)
      .bg(t.popover)
      .shadow_md()
      .children(
        choices.map(([value, label]) => {
          const on = now === value;
          return h_flex()
            .id(`st-wsl-${value ?? "windows"}`)
            .px(10)
            .py(6)
            .gap(12)
            .items_center()
            .justify_between()
            .rounded(6)
            .cursor_pointer()
            .hover((s) => s.bg(t.hover))
            .on_click((_e, cx) => this.selectWsl(value, cx))
            .child(div().text_size(13).text_color(on ? t.foreground : t.muted).child(label))
            .when(on, (el) => el.child(svg("mods/workspace-chrome/check.svg").size(12).text_color(t.accent)));
        }),
      );
  }

  herdStatus(t) {
    const status = this.herd;
    let title = "Reading herd status…";
    let subtitle = "";
    let color = t.dim;
    let cloud = false;
    let paused = false;
    let canInvite = false;
    let canSetup = false;
    if (status?.error) {
      const unsupported = ["usage", "unknown_method", "method_not_found"].includes(status.error.kind);
      title = unsupported ? "Update herdr-core" : "Herd status unavailable";
      subtitle = unsupported ? "Install the latest herdr-core to use Your herd." : status.error.message;
    } else if (status?.sync_state === "removed") {
      title = "Removed";
      subtitle = "This computer was removed from the herd and needs a new invite to rejoin.";
      color = t.blocked;
    } else if (status?.equivocated || status?.sync_state === "equivocated") {
      title = "Quarantined";
      subtitle = "Network conflict detected";
      color = t.blocked;
    } else if (status?.joined) {
      if (status.relay_state === "cut" || status.relay_state === "expired") {
        paused = true;
        title = "Relay access paused";
        color = t.working;
        cloud = true;
        subtitle = "Check your account to restore relay access.";
      } else if (status.sync_state === "kx_mismatch") {
        title = "Update needed";
        color = t.working;
        subtitle = "Update herdr-core to sync.";
      } else if (status.sync_state === "connected") {
        canInvite = status.admin;
        title = "Connected";
        color = t.ansi2;
        cloud = status.mode === "hosted";
        const relay = status.relays?.[0]?.replace(/^https?:\/\//, "").replace(/\/$/, "");
        subtitle = cloud ? "Herdr Cloud" : ["Self-hosted", relay].filter(Boolean).join(" · ");
      } else {
        title = "Offline";
        subtitle = "Reconnecting to herd…";
      }
    } else if (status?.joined === false) {
      canSetup = true;
      title = "Set up your herd";
      subtitle = "Connect another computer or your phone.";
    }

    const controls = h_flex().gap(7).flex_wrap().items_center();
    if (cloud) controls.child(this.button(t, "st-herd-cloud", "cloud.herdr.dev ↗", (_e, cx) => cx.open_url("https://cloud.herdr.dev")));
    if (canInvite) controls.child(this.button(t, "st-herd-invite", "+ Invite a device", () => openHerd("invite")));
    if (canSetup) controls.child(this.button(t, "st-herd-setup", "Set up", () => openHerd()));
    return v_flex().gap(5).mb(14).rounded(9).border_1().border_color(paused ? t.working + "60" : t.border)
      .bg(paused ? t.working + "12" : t.background)
      .child(this.row(t, title, subtitle, h_flex().gap(8).items_center()
        .child(div().size(8).rounded_full().bg(color)).child(controls)))
      .when(status?.joined && !status.admin, el => el.child(div().px(16).pb(12).text_size(12).text_color(t.muted).child("Limited access")));
  }

  herdAction(args, cx) {
    if (this.herdBusy) return;
    this.herdBusy = true;
    this.herdError = null;
    cx.notify();
    cx.spawn(async cx => {
      try {
        await herdCommand(args);
        if (args[0] === "network" || args[1] === "rm" && !args.includes("--ssh")) this.herdDevice = null;
        this.herdConfirm = false;
        await this.loadMachines();
      } catch (error) {
        this.herdError = error.message;
      } finally {
        this.herdBusy = false;
        cx.notify();
      }
    });
  }

  memberRow(t, member, machines, device = false) {
    const machine = machines.find(m => m.key === member.key || m.shadows_network === member.name);
    const online = ["connected", "online"].includes(machine?.state) || Boolean(device && member.core_id);
    const about = [device ? accessLabel(member) : "Your herd", member.blocked ? "Blocked" : online ? "Online" : "Offline",
      machine?.version && "hc " + machine.version].filter(Boolean).join(" · ");
    return this.row(t, member.name, about, h_flex().items_center().gap(10)
      .child(div().size(7).rounded_full().bg(online && !member.blocked ? t.ansi2 : t.dim))
      .child(this.button(t, "st-device-" + member.key, "›", (_e, cx) => {
        this.herdDevice = member.key;
        this.herdConfirm = false;
        this.herdError = null;
        cx.notify();
      })));
  }

  deviceDetail(t, member) {
    const machines = (this.herd.members ?? []).filter(m => !m.blocked && m.inbound !== "nobody");
    const all = member.outbound === "everyone";
    const limited = !all || Boolean(member.expires_at);
    const scope = new Set((member.outbound ?? "").split(","));
    const selected = machine => all || scope.has(machine.name);
    const canChange = this.herd.admin && !this.herdBusy;
    const lastAdmin = member.admin && this.herd.members.filter(m => m.admin && !m.expires_at).length <= 1;
    const back = this.button(t, "st-device-back", "← Back", (_e, cx) => {
      this.herdDevice = null; this.herdConfirm = false; this.herdError = null; cx.notify();
    });
    const key = member.fingerprint ?? member.key;
    const admin = !canChange || lastAdmin || limited ? div().text_size(12).text_color(t.muted).child(member.admin ? "On" : "Off")
      : this.button(t, "st-device-admin", member.admin ? "On" : "Off", (_e, cx) => {
        this.herdAction(["machine", "access", member.key, "--admin", member.admin ? "off" : "on"], cx);
      });
    const accessRows = [
      this.row(t, limited ? "Limited access" : "Full access", limited ? "" : "Every machine, no end", div()),
      this.row(t, "Manage the herd", lastAdmin ? "At least one admin is required." : limited ? "Admins need full access with no expiry." : "", admin),
    ];
    if (limited) {
      accessRows.push(v_flex().gap(8).px(16).py(12)
        .child(div().text_size(12).text_color(t.muted).child("Can reach these machines"))
        .child(h_flex().gap(5).flex_wrap().children(machines.map(machine => {
          const on = selected(machine);
          const label = (on ? "✓ " : "") + machine.name;
          if (!canChange) return div().px(6).text_size(12).text_color(on ? t.foreground : t.dim).child(label);
          return this.button(t, "st-device-scope-" + machine.key, label, (_e, cx) => {
            const keys = machines.filter(other => other.key === machine.key ? !on : selected(other)).map(other => other.key);
            const outbound = keys.length === machines.length ? "everyone" : keys.join(",") || "off";
            this.herdAction(["machine", "access", member.key, "--outbound", outbound], cx);
          });
        }))));
      if (member.expires_at) {
        const days = Math.max(0, Math.ceil((member.expires_at - Date.now() / 1000) / 86400));
        const expiry = h_flex().gap(6).flex_wrap();
        if (canChange) {
          expiry.child(this.button(t, "st-device-extend", "Extend +7d", (_e, cx) => {
            const seconds = Math.max(0, Math.ceil(member.expires_at - Date.now() / 1000)) + 604800;
            this.herdAction(["machine", "access", member.key, "--extend", seconds + "s"], cx);
          }));
          expiry.child(this.button(t, "st-device-no-expiry", "Remove expiry", (_e, cx) => {
            this.herdAction(["machine", "access", member.key, "--no-expiry"], cx);
          }));
        }
        accessRows.push(this.row(t, days ? "Access ends in " + days + (days === 1 ? " day" : " days") : "Access expired", "", expiry));
      }
    }
    return v_flex().gap(10)
      .child(this.row(t, member.name, member.inbound === "nobody" ? "Other devices" : "Your herd", back))
      .child(this.group(t, "Access", accessRows))
      .child(this.group(t, "Key", [this.row(t, key, "", this.button(t, "st-device-copy", this.herdCopied === key ? "Copied" : "Copy", (_e, cx) => {
        cx.write_to_clipboard(key); this.herdCopied = key; cx.notify();
      }))]))
      .when(this.herd.admin, el => el.child(this.herdDanger(t, "Remove from herd",
        "Remove " + member.name + "? This device will need a new invite to rejoin.",
        ["machine", "rm", member.key])));
  }

  herdDanger(t, title, about, args) {
    const buttons = h_flex().gap(6).flex_wrap();
    if (this.herdConfirm) {
      buttons.child(this.button(t, "st-herd-cancel", "Cancel", (_e, cx) => { this.herdConfirm = false; cx.notify(); }));
    }
    if (!this.herdBusy) {
      buttons.child(this.button(t, "st-herd-danger", title, (_e, cx) => {
        if (this.herdConfirm) this.herdAction(args, cx);
        else { this.herdConfirm = true; cx.notify(); }
      }).text_color(t.blocked));
    }
    return v_flex().mt(9).rounded(8).border_1().border_color(this.herdConfirm ? t.blocked + "66" : t.border)
      .bg(this.herdConfirm ? t.blocked + "12" : t.background)
      .child(this.row(t, title, this.herdConfirm ? about : "", buttons));
  }

  machines(t) {
    const version = updates().core.version;
    const activeWsl = settings()?.wsl ?? null;
    const selectedWsl = this.person.wsl ?? null;
    const hasWsl = window()?.platform === "windows" && (this.wslDistros.length > 0 || Boolean(selectedWsl) || Boolean(activeWsl));
    const connected = Boolean(version);
    const pendingRestart = hasWsl && selectedWsl !== activeWsl;
    const localAbout = `${activeWsl ? `WSL (${activeWsl}) · ` : ""}${connected || !hasWsl ? "Connected · " : ""}${version ? `hc ${version}` : "hc version unknown"}${pendingRestart ? ` · Restart to switch to ${selectedWsl ?? "Windows"}` : ""}`;
    const restartBtn = div()
      .id("st-wsl-restart")
      .px(12)
      .py(5)
      .rounded(7)
      .cursor_pointer()
      .bg(t.accent)
      .text_color(t.accent_foreground)
      .text_size(13)
      .font_semibold()
      .hover((s) => s.opacity(0.9))
      .on_click(() => run("app.restart"))
      .child("Restart");
    const statusDot = div().w(7).h(7).rounded(4).bg(t.ansi2);
    const localControl = hasWsl
      ? h_flex()
          .gap(8)
          .items_center()
          .child(this.wslButton(t))
          .when(pendingRestart, (el) => el.child(restartBtn))
          .when(connected, (el) => el.child(statusDot))
      : statusDot;
    const members = this.herd?.members ?? [];
    const allMachines = this.machineList ?? [];
    const remote = allMachines.filter(m => !m.temporary);
    const hidden = new Set(allMachines.filter(m => m.temporary).map(m => m.key));
    const ssh = remote.filter(m => !m.network);
    const detail = members.find(m => m.key === this.herdDevice);
    const error = div().text_size(12.5).text_color(t.blocked).child(this.herdError ?? "");
    if (detail) return v_flex().gap(8).child(this.deviceDetail(t, detail))
      .when(Boolean(this.herdError), el => el.child(error));
    const rows = [
      this.row(t, this.herd?.own_name ?? "This computer", this.herd?.own_name ? "This computer · " + localAbout : localAbout, localControl).id("st-local-machine"),
      ...(hasWsl && this.wslListError ? [this.row(t, "WSL", this.wslListError, div())] : []),
      ...remote.filter(m => m.network && !members.some(member => member.key === m.key)).map(m => this.row(t, m.name, "Your herd", div())),
      ...members.filter(m => !m.is_self && m.inbound !== "nobody" && !m.blocked && !hidden.has(m.key)
        && !ssh.some(s => s.shadows_network === m.name)).map(m => this.memberRow(t, m, remote)),
      ...ssh.map(m => this.machineRow(t, m, version)),
    ];
    const footer = v_flex().w_full().min_h(52).px(16).py(12).gap(8).justify_center()
      .when(this.machineList === null && !this.machineError, (el) => el.child(h_flex().gap(8).items_center().child(svg("mods/workspace-chrome/spinner.svg").size(12).text_color(t.working).spin(900)).child(div().text_size(12).text_color(t.muted).child("Reading machines…"))))
      .when(this.machineList && remote.length === 0, (el) => el.child(div().text_size(12).text_color(t.muted).child("No other machines yet.")))
      .when(Boolean(this.machineError), (el) => el.child(div().text_size(12).text_color(t.blocked).child(this.machineError)))
      .when(Boolean(this.machineNotice), (el) => el.child(div().text_size(12).text_color(t.ansi2).child(this.machineNotice)))
      .child(h_flex().child(this.button(t, "st-m-add", "+ Add SSH machine", () => openHerd("ssh"))));
    const devices = members.filter(m => !m.is_self && m.inbound === "nobody");
    return v_flex().gap(8).child(this.herdStatus(t))
      .child(this.group(t, "Machines", [...rows, footer], "Shown in your sidebar"))
      .when(devices.length > 0, el => el.child(this.group(t, "Other devices",
        devices.map(m => this.memberRow(t, m, allMachines, true)), "Phones & outbound-only peers · not shown in sidebar")))
      .when(this.herd?.joined, el => el.child(this.herdDanger(t, "Leave this herd",
        "This computer will lose access to your herd and need a new invite to rejoin.", ["network", "leave"])))
      .when(Boolean(this.herdError), el => el.child(error));
  }

  // Alerts ---------------------------------------------------------------

  alerts(t) {
    const sounds = this.person.sounds ?? {};
    const on = sounds.enabled !== false;
    const file = (f) => (f ? f.split(/[\\/]/).pop() : "Herdr's sound");
    const soundCard = this.group(t, "Sounds", [
      this.row(
          t,
          "Play sounds",
          "When an agent needs you, and when one finishes while you're not looking. A note shows in the corner either way.",
          this.toggle(t, "st-sounds", on, (_e, cx) => this.change((p) => (p.sounds = { ...(p.sounds ?? {}), enabled: !on }), cx)),
      ),
      this.row(t, "An agent needs you", file(sounds.blocked), this.button(t, "st-play-blocked", "Play", () => playSound("blocked"))),
      this.row(t, "An agent finished", file(sounds.done), this.button(t, "st-play-done", "Play", () => playSound("done"))),
    ], "Want your own sounds? Ask your agent to set sounds.done and sounds.blocked in settings.json to an MP3.");
    if (window()?.platform !== "macos") return soundCard;
    const dockBadge = this.person.dock_badge !== false;
    const notchIsland = this.person.notch_island !== false;
    return v_flex().w_full().gap(26)
      .child(soundCard)
      .child(this.group(t, "Dock badge", [
        this.row(
          t,
          "Show agent count",
          "Show the number of agents that need you or finished while you weren't looking on the Dock icon.",
          this.toggle(t, "st-dock-badge", dockBadge, (_e, cx) =>
            this.change((p) => {
              if (dockBadge) p.dock_badge = false;
              else delete p.dock_badge;
            }, cx),
          ),
        ),
      ]))
      .child(this.group(t, "Notch island", [
        this.row(
          t,
          "Show live activity",
          "Show active workspace agents around the top edge of the screen while they are running.",
          this.toggle(t, "st-notch-island", notchIsland, (_e, cx) =>
            this.change((p) => {
              if (notchIsland) p.notch_island = false;
              else delete p.notch_island;
            }, cx),
          ),
        ),
      ]));
  }

  // Updates --------------------------------------------------------------

  updates(t) {
    const u = updates();
    const a = u.app;
    const c = u.core;
    const checks = !u.off_because && u.checks !== false;
    const at = (secs) => {
      const d = new Date(secs * 1000);
      return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
    };
    const asked = this.asked && Date.now() - this.asked < 3000;
    const current = !a.ready && !a.available && !c.ready;
    const result = u.checking ? null : u.checked
      ? `${current ? `${asked ? "✓ " : ""}Up to date. ` : ""}Checked at ${at(u.checked)}.`
      : u.check_failed
        ? "No successful check. Check your connection and try again."
        : u.mode === "off" ? "Automatic checks are off." : "Checks for updates every hour.";
    const check = u.checking
      ? div().px(12).py(5).text_size(13).text_color(t.dim).child("Checking…")
      : this.button(t, "st-check-updates", "Check now", (_e, cx) => {
          this.asked = Date.now();
          run("app.check_updates");
          cx.notify();
        });
    const primary = (id, label, f) =>
      div().id(id).px(12).py(5).rounded(7).cursor_pointer().bg(t.accent).text_color(t.accent_foreground).text_size(13).font_semibold().hover((s) => s.opacity(0.9)).on_click(f).child(label);
    const disabled = "Updates are turned off by HERDR_APP_NO_UPDATE.";
    const ready = !u.off_because && a.updates && a.ready;
    const staged = !ready ? null : u.mode === "auto"
      ? `${ready} is ready. It installs when you quit or restart.`
      : `${ready} is ready. Restart to install it.`;
    let app;
    if (u.off_because) {
      app = [disabled, null];
    } else if (!a.updates) {
      app = ["This build updates with git.", null];
    } else if (a.downloading) {
      app = [a.available ? `Downloading ${a.available}…` : "Downloading…", null];
    } else if (a.available || a.error) {
      app = [
        a.error ? `Download failed. ${a.error}` : `${a.available} is available.`,
        a.available ? primary("st-app-download", a.error ? "Try again" : "Download", () => run("app.download_update")) : null,
      ];
    } else {
      app = [null, null];
    }
    const core = u.off_because
      ? ["In-app core updates are off.", null]
      : c.managed
        ? [`Managed by ${c.managed}.${c.ready ? ` ${c.ready} is available.` : ""}`, null]
        : c.updating
          ? ["Updating… your terminals keep running.", null]
          : c.error
            ? [`The update failed: ${c.error}`, primary("st-core-retry", "Try again", () => run("app.update_core"))]
            : c.ready
              ? [`${c.ready} is available. Your terminals keep running through the update.`, primary("st-core-update", "Update herdr-core", () => run("app.update_core"))]
              : checks
                ? [null, null]
                : ["This build does not check for new core releases.", null];

    const descriptions = {
      auto: "Checks hourly and installs downloaded updates when you quit or restart.",
      notify: "Checks hourly. You choose when to download and restart.",
      off: "Checks only when you choose Check now.",
    };
    return v_flex().w_full().gap(26)
      .when(checks, (el) => el.child(this.group(t, "Update mode", [
        this.row(t, "App updates", descriptions[u.mode], this.segmented(t, "st-updates", [
          ["auto", "Automatic"], ["notify", "Notify only"], ["off", "Off"],
        ], u.mode, (value, cx) => this.change((p) => {
          if (value === "auto") delete p.updates;
          else p.updates = value;
        }, cx))),
        this.row(t, "Check for updates", result, check),
      ])))
      .child(this.group(t, "Orbit", [
        this.row(t, `Orbit ${a.version}`, [app[0], staged].filter(Boolean).join(" "), h_flex().max_w_full().flex_wrap().gap(8)
          .child(this.button(t, "st-whats-new", "What's new", () => { closeOverlay(props()?.overlay); run("app.whats_new"); }))
          .when(Boolean(app[1]), (el) => el.child(app[1]))
          .when(Boolean(ready), (el) => el.child(primary("st-app-update", "Restart to update", () => run("app.update"))))),
      ]))
      .child(this.group(t, "herdr-core", [
        this.row(t, `herdr-core ${c.version ?? ""}`, core[0], core[1] ?? div()),
      ]));
  }


  // Privacy --------------------------------------------------------------

  // A report as it goes out, one line per line of JSON.
  report(t, id, title, about, report) {
    const lines = JSON.stringify(report, null, 2).split("\n");
    return v_flex()
      .w_full()
      .px(16)
      .py(12)
      .gap(4)
      .child(div().text_size(13.5).text_color(t.foreground).child(title))
      .when(Boolean(about), (el) => el.child(div().text_size(12).line_height("17px").text_color(t.muted).child(about)))
      .child(
        v_flex()
          .id(id)
          .mt(4)
          .w_full()
          .min_w(0)
          .p(10)
          .rounded(8)
          .border_1()
          .border_color(t.border)
          .bg(t.background)
          .children(lines.map((l) => div().font_family(DEFAULT_FONT).text_size(12).line_height("17px").text_color(t.muted).child(l || " "))),
      );
  }

  privacy(t) {
    const s = telemetry();
    const on = s ? s.setting : this.person.telemetry !== false;
    const at = (secs) => new Date(secs * 1000).toLocaleString();
    const why = s?.off_because ? `Off for now: ${s.off_because} is set where Herdr started.` : null;
    const rows = [
      this.row(
          t,
          "Share anonymous usage data",
          why ?? "Once a day: which agents and features you use, how many spaces and tabs, your system and Herdr's version. Never what's in your terminals, never names of files, folders or projects.",
          this.toggle(t, "st-telemetry", on, (_e, cx) =>
            this.change((p) => {
              if (on) p.telemetry = false;
              else delete p.telemetry;
            }, cx),
          ),
      ),
      this.row(
          t,
          "What we send",
          s && !s.sends ? "This build never sends: it's built from source. You can still see what a release would send." : "Exactly what leaves your computer, word for word.",
          this.button(t, "st-telemetry-show", this.showData ? "Hide" : "Show", (_e, cx) => {
            this.showData = !this.showData;
            cx.notify();
          }),
      ),
    ];
    if (!this.showData) return this.group(t, "Usage data", rows);
    if (!s?.enabled) return this.group(t, "Usage data", rows, "Nothing is collected or sent while it's off.");
    rows.push(...s.queued.map((r, i) => this.report(t, `st-tq-${i}`, `Waiting to send: ${r.day}`, "Sent as is, soon.", r)));
    if (s.draft) rows.push(this.report(t, "st-td", "Today so far", "A draft: it changes until the day ends (UTC), then goes out once.", s.draft));
    if (s.last_sent) rows.push(this.report(t, "st-tl", `Last sent: ${s.last_sent.report.day}`, `Sent ${at(s.last_sent.at)}.`, s.last_sent.report));
    return this.group(t, "Usage data", rows);
  }

  // Hooks ----------------------------------------------------------------

  hookManagerScript() {
    return `${appHome()}/integrations/hook-manager.mjs`;
  }

  async runHookManager(args) {
    const script = this.hookManagerScript();
    const bins = this.nodeBin ? [this.nodeBin] : NODE_CANDIDATES;
    let spawnErr = null;
    for (const bin of bins) {
      let r;
      try {
        r = await exec(bin, [script, ...args]);
      } catch (e) {
        spawnErr = e;
        continue;
      }
      this.nodeBin = bin;
      let payload = null;
      try { payload = JSON.parse(r.stdout || ""); } catch {}
      if (r.code !== 0) {
        const rawErr = payload?.error || (r.stderr || r.stdout || "").trim();
        if (/Cannot find module|ERR_MODULE_NOT_FOUND|ENOENT/i.test(rawErr)) {
          throw new Error(`Hook manager not installed (${script}). Run herdr-mods/scripts/install.mjs first.`);
        }
        throw new Error(rawErr || `Hook manager failed (exit ${r.code}).`);
      }
      if (!payload || typeof payload !== "object") {
        throw new Error("Hook manager returned invalid JSON.");
      }
      return payload;
    }
    throw new Error(`Node.js not found (${String(spawnErr?.message ?? spawnErr ?? "exec failed")}).`);
  }

  async loadHooks() {
    if (this.hookLoading) return;
    this.hookLoading = true;
    try {
      const data = await this.runHookManager(["status", "--json"]);
      if (!Array.isArray(data.agents)) throw new Error("Hook manager returned unexpected status.");
      this.hookState = data.agents;
      this.hookError = null;
    } catch (e) {
      this.hookError = String(e?.message ?? e);
    } finally {
      this.hookLoading = false;
    }
  }

  toggleHook(agent, cx) {
    if (!agent?.id || this.hookBusy[agent.id]) return;
    const action = agent.enabled ? "disable" : "enable";
    this.hookBusy[agent.id] = action;
    this.hookNotice = null;
    cx.notify();
    cx.spawn(async (cx) => {
      try {
        const res = await this.runHookManager([action, agent.id, "--json"]);
        if (Array.isArray(res?.status?.agents)) {
          this.hookState = res.status.agents;
          this.hookError = null;
        } else {
          await this.loadHooks();
        }
        if (action === "enable" && res.note) {
          this.hookNotice = res.note;
        } else if (action === "disable" && Array.isArray(res.clearedTerminals) && res.clearedTerminals.length > 0) {
          const n = res.clearedTerminals.length;
          this.hookNotice = `Disabled ${agent.name} hook and cleared ${n} live terminal binding${n === 1 ? "" : "s"}.`;
        } else if (res.backupDir) {
          this.hookNotice = `${action === "enable" ? "Enabled" : "Disabled"} ${agent.name} hook (backup saved).`;
        }
      } catch (e) {
        const msg = String(e?.message ?? e);
        this.hookError = msg;
        notify({ title: `${agent.name} hook failed`, body: msg, level: "error" });
        await this.loadHooks();
      } finally {
        delete this.hookBusy[agent.id];
      }
      cx.notify();
    });
  }

  cleanupLegacyHooks(cx) {
    if (this.hookBusy._legacy) return;
    this.hookBusy._legacy = true;
    this.hookNotice = null;
    cx.notify();
    cx.spawn(async (cx) => {
      try {
        const res = await this.runHookManager(["cleanup-legacy", "--json"]);
        if (Array.isArray(res?.status?.agents)) {
          this.hookState = res.status.agents;
          this.hookError = null;
        } else {
          await this.loadHooks();
        }
        this.hookNotice = res.backupDir
          ? `Removed legacy TUI hooks (backup: ${res.backupDir}).`
          : "Legacy TUI hooks cleaned up.";
      } catch (e) {
        const msg = String(e?.message ?? e);
        this.hookError = msg;
        notify({ title: "Legacy hook cleanup failed", body: msg, level: "error" });
      } finally {
        delete this.hookBusy._legacy;
      }
      cx.notify();
    });
  }

  hooks(t) {
    const sections = [];
    const header = h_flex()
      .w_full()
      .items_center()
      .justify_between()
      .gap(12)
      .px(2)
      .pb(10)
      .child(div().text_size(13).font_semibold().text_color(t.foreground).child("Session binding hooks"))
      .child(
        this.button(t, "st-hooks-refresh", this.hookLoading ? "Checking…" : "Refresh", (_e, cx) => {
          cx.spawn(async (cx) => {
            await this.loadHooks();
            cx.notify();
          });
        }).flex_none(),
      );

    if (!this.hookState) {
      const body = this.hookError
        ? this.card(t, [
            this.row(
              t,
              "Unable to load agent hooks",
              this.hookError,
              this.button(t, "st-hooks-retry", "Retry", (_e, cx) => {
                cx.spawn(async (cx) => {
                  await this.loadHooks();
                  cx.notify();
                });
              }),
            ),
          ])
        : this.card(t, [
            this.row(t, "Checking agent hooks…", "Reading local agent hook configurations.", div()),
          ]);
      return v_flex().w_full().child(header).child(body);
    }

    const rows = this.hookState.map((agent) => {
      const busy = Boolean(this.hookBusy[agent.id]);
      const parts = [agent.description || ""];
      if (agent.error) parts.push(`Error: ${agent.error}`);
      else if (agent.note) parts.push(agent.note);
      if (!agent.detected) parts.push("Not detected locally.");
      const about = parts.filter(Boolean).join(" ");
      const control = busy
        ? div().text_size(12.5).text_color(t.muted).child("Updating…")
        : this.toggle(t, `st-hook-${agent.id}`, Boolean(agent.enabled), (_e, cx) => this.toggleHook(agent, cx));
      return this.row(t, agent.name || agent.id, about, control);
    });

    sections.push(
      v_flex()
        .w_full()
        .child(header)
        .child(this.card(t, rows))
        .child(
          this.caption(
            t,
            "Each toggle updates that agent's hook config directly (backed up to ~/backups/) so Chat panes stay bound to the exact session across /new, /resume, and /fork.",
          ),
        ),
    );

    if (this.hookError) {
      sections.push(
        this.card(t, [
          this.row(t, "Last hook operation failed", this.hookError, div()),
        ]),
      );
    }

    if (this.hookNotice) {
      sections.push(
        div()
          .px(12)
          .py(9)
          .rounded(9)
          .border_1()
          .border_color(t.border)
          .bg(t.surface)
          .text_size(12.5)
          .text_color(t.muted)
          .child(this.hookNotice),
      );
    }

    const legacyAgents = this.hookState.filter((a) => a.legacyDetected);
    if (legacyAgents.length > 0) {
      const names = legacyAgents.map((a) => a.name || a.id).join(", ");
      sections.push(
        this.group(t, "Legacy hooks", [
          this.row(
            t,
            "Old TUI herdr-agent-state hooks found",
            `Detected in ${names}. Safe to back up to ~/backups/ and remove.`,
            this.button(
              t,
              "st-hooks-cleanup",
              this.hookBusy._legacy ? "Cleaning…" : "Clean up",
              (_e, cx) => this.cleanupLegacyHooks(cx),
            ),
          ),
        ]),
      );
    }

    return v_flex().w_full().gap(20).children(sections);
  }

  // ----------------------------------------------------------------------

  render(cx) {
    const t = theme();
    const u = updates();
    const waiting = Boolean(u.app.ready || (u.app.available && !(u.mode === "auto" && u.app.downloading)) || (u.core.ready && !u.core.managed));
    const viewport = globalThis.window.viewport_size();
    const zoom = settings().zoom;
    const compact = viewport.width / zoom < 700;
    const nav = v_flex()
      .min_h_full()
      .p(10)
      .gap(2)
      .child(div().px(10).pt(6).pb(12).text_size(16).font_semibold().text_color(t.foreground).child("Settings"))
      .children(
        SECTIONS.map((s) => {
          const on = s.id === this.section;
          return h_flex()
            .id(`st-s-${s.id}`)
            .gap(10)
            .px(10)
            .py(7)
            .items_center()
            .rounded(7)
            .cursor_pointer()
            .bg(on ? t.raised : "#00000000")
            .hover((st) => st.bg(t.hover))
            .on_click((_e, cx) => this.openSection(s.id, cx))
            .child(svg(I(s.icon)).size(15).text_color(on ? t.accent : t.dim))
            .child(div().flex_1().text_size(13.5).text_color(on ? t.foreground : t.muted).child(s.title))
            .when(s.id === "updates" && waiting, (el) => el.child(div().w(7).h(7).rounded(4).bg(t.accent)));
        }),
      );
    return h_flex()
      .id("settings")
      .track_focus(this.handle)
      .when(Boolean(this.picking), (el) => el.on_action("overlay.close", (_e, cx) => {
        this.picking = null;
        this.handle.focus();
        cx.stop_propagation();
        cx.notify();
      }))
      .w_full()
      .h(Math.max(1, Math.min(620, viewport.height * 0.85 / zoom - 2)))
      .min_h(0)
      .items_start()
      .on_key_down((e, cx) => {
        const k = e.key;
        if (this.shortcutCapturing && k === "escape") {
          this.stopShortcutCapture(cx);
          this.handle.focus();
          cx.stop_propagation();
          return;
        }
        if (this.machineEdit) {
          if (k === "escape") this.machineEdit = null;
          else return;
          this.handle.focus();
          cx.stop_propagation();
          cx.notify();
          return;
        }
        if (k === "escape") {
          if (this.picking) this.picking = null;
          else return this.close();
          this.handle.focus();
        } else return;
        cx.stop_propagation();
        cx.notify();
      })
      .child(div()
        .id("st-nav")
        .flex_none()
        .w(compact ? 148 : 190)
        .h_full()
        .min_h(0)
        .border_r(1)
        .border_color(t.border)
        .overflow_y_scrollbar()
        .child(nav.child(div().flex_1()).child(
          this.button(t, "st-feedback", "Send feedback", () => { closeOverlay(props()?.overlay); run("app.feedback"); }).whitespace_nowrap(),
        )))
      .child(
        // A bar that always shows: the pages are taller than the dialog and
        // people should see that they scroll.
        div()
          .relative()
          .flex_1()
          .min_w(0)
          .h_full()
          .child(
            div()
              .id("st-body")
              .size_full()
              .overflow_y_scroll()
              // Padding inside, not on the scroll area: there it counts as
              // content and a page that fits still shows a bar.
              .child(
                div()
                  .px(compact ? 14 : 28)
                  .py(compact ? 16 : 22)
                  .child(
                    this.section === "look"
                      ? this.look(t, cx)
                      : this.section === "keyboard"
                        ? this.keyboard(t)
                      : this.section === "machines"
                        ? this.machines(t)
                      : this.section === "hooks"
                        ? this.hooks(t)
                      : this.section === "alerts"
                        ? this.alerts(t)
                        : this.section === "privacy"
                          ? this.privacy(t)
                          : this.updates(t),
                  ),
              ),
          )
          .child(Scrollbar.vertical("st-body").mode("always").absolute().inset_0()),
      );
  }
}
