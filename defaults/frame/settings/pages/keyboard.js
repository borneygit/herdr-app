import { div } from "gpui-kit";
import { h_flex, v_flex, InputState, Input } from "gpui-base";
import { layout, shared, appHome, readTextFile, window, commands } from "herdr";
import { buildScopePills, computeOverrides, diagnoseLayoutBindings, filterShortcuts, parseKeysConfig } from "../shortcuts.js";

const SHORTCUT_TYPES = {
  command: "Command", object: "Command with arguments", send: "Send text", mod: "Mod command",
  terminal: "Terminal passthrough", reserved: "Locked · System shortcut", unknown: "Invalid action",
};

export const keyboardPage = {
  initKeyboard() {
    this.shortcutInput = InputState.new({ placeholder: "Shortcut, command, or scope" });
    this.shortcutInput.on("change", (_e, cx) => cx.notify());
    this.shortcutScope = "All";
  },

  optionKey(t) {
    const choices = [
      ["auto", "Automatic (Alt on US keyboards)"],
      ["on", "Alt"],
      ["off", "Types characters"],
      ["left", "Left Option is Alt"],
      ["right", "Right Option is Alt"],
    ];
    const rows = choices.map(([value, label], i) => {
      const on = (this.person.option_as_alt ?? "auto") === value;
      return h_flex()
        .id(`st-option-${value}`)
        .gap(10)
        .min_h(52)
        .px(16)
        .py(12)
        .items_center()
        .when(i === 0, (el) => el.rounded_t(10))
        .when(i === choices.length - 1, (el) => el.rounded_b(10))
        .cursor_pointer()
        .hover((s) => s.bg(t.rowHover))
        .on_click((_e, cx) => this.change((p) => { p.option_as_alt = value; }, cx, "option"))
        .child(div().text_color(on ? t.accent : t.muted).child(on ? "◉" : "○"))
        .child(div().text_size(13.5).font_medium().text_color(t.foreground).child(label));
    });
    if (this.settingsErrors?.option) rows.push(div().px(16).py(8).child(this.notice(t, this.settingsErrors.option)));
    return this.group(t, "Option key", rows, "Use Option for terminal shortcuts or to type accents and special characters.");
  },

  refreshShortcuts(cx) {
    const request = (this.shortcutRequest ?? 0) + 1;
    this.shortcutRequest = request;
    cx.spawn(async (cx) => {
      const home = appHome();
      const [keys, error] = await Promise.allSettled([
        readTextFile(`${home}/keys.json`), readTextFile(`${home}/keys.error`),
      ]);
      if (request !== this.shortcutRequest) return;
      const readError = (file, result) => `Could not read ${file}: ${String(result.reason?.message ?? result.reason)}`;
      const errorText = keys.status === "rejected" ? readError("keys.json", keys)
        : error.status === "rejected" ? readError("keys.error", error) : error.value;
      const names = new Set(commands().map(({ name }) => name));
      this.shortcutConfig = parseKeysConfig(keys.value, errorText, names, window()?.platform === "macos");
      cx.notify();
    });
  },

  shortcutRow(t, entry, mac) {
    const status = [entry.scope, SHORTCUT_TYPES[entry.actionInfo.type]].join(" · ");
    return h_flex().w_full().px(12).py(8).gap(10).items_start().flex_wrap()
      .child(div().flex_none().max_w_full().px(7).py(2).rounded(5).border_1().border_color(t.border)
        .bg(t.raised).text_size(12).text_color(t.foreground).child(mac ? entry.formattedMac : entry.formatted))
      .child(v_flex().flex_grow(1).flex_basis(180).min_w(0).gap(3)
        .child(div().text_size(13).text_color(t.foreground).child(entry.actionInfo.command || entry.summary))
        .when(Boolean(entry.actionInfo.command && entry.detail), (el) => el.child(this.caption(t, entry.detail).pt(0)))
        .child(div().text_size(12).text_color(t.muted).child(status))
        .children([entry.overrideText, entry.focusOverrideText].filter(Boolean).map((label) => div().text_size(12).text_color(t.muted).child(label)))
        .when(Boolean(entry.issue), (el) => el.child(div().text_size(12).text_color(t.accent).child(`Issue · ${entry.issue.message}`))));
  },

  keyboard(t) {
    const mac = window()?.platform === "macos";
    const page = v_flex().w_full().gap(18).when(mac, (el) => el.child(this.optionKey(t)));
    const config = this.shortcutConfig;
    if (!config) return page.child(this.caption(t, "Loading shortcuts…"));

    const activeLayout = shared("layout") ?? "main";
    const entries = diagnoseLayoutBindings(computeOverrides(config.entries, activeLayout, mac), layout(), activeLayout);
    const pills = buildScopePills(entries);
    const scope = pills.includes(this.shortcutScope) ? this.shortcutScope : "All";
    const matches = filterShortcuts(entries, this.shortcutInput.value(), scope, mac);
    const layoutIssues = entries.filter((entry) => entry.issue?.layout).length;
    const select = (selection) => (_event, cx) => { this.shortcutScope = selection; cx.notify(); };

    return page.child(v_flex().w_full().gap(8)
      .child(this.heading(t, "Shortcuts").pb(0))
      .child(this.caption(t, "Read-only shortcut list from keys.json").pt(0))
      .when(config.locked, (el) => el.child(v_flex().id("st-keys-error").gap(5).p(10).rounded(7).bg(t.raised)
        .child(div().text_size(13).font_semibold().text_color(t.accent).child("Shortcuts locked · Click Keyboard to reload after fixing the error"))
        .child(div().text_size(12).text_color(t.foreground).child(config.error))))
      .when(layoutIssues > 0, (el) => el.child(h_flex().id("st-keys-issues-banner").gap(8).p(10).items_center().flex_wrap().rounded(7).bg(t.raised)
        .child(div().text_size(13).text_color(t.foreground).child(`${layoutIssues} layout binding ${layoutIssues === 1 ? "issue" : "issues"} · ${activeLayout}`))
        .child(this.button(t, "st-keys-show-issues", "Show issues", select("Issues")))))
      .child(v_flex().id("st-keys-search").gap(5)
        .child(div().text_size(12).text_color(t.foreground).child("Search shortcuts"))
        .child(Input.new(this.shortcutInput).w_full().h(32).px(10).rounded(7).border_1().border_color(t.input)
          .bg(t.background).text_size(13).text_color(t.foreground)))
      .child(h_flex().items_center().gap(6).flex_wrap().child(div().text_size(12).text_color(t.muted).child("Scope"))
        .children(pills.map((pill) => this.button(t, `st-keys-scope-${pill.toLowerCase()}`, pill, select(pill))
          .rounded(14).bg(pill === scope ? t.accent : t.surface).text_color(pill === scope ? t.accent_foreground : t.foreground))))
      .child(matches.length ? this.card(t, matches.map((entry) => this.shortcutRow(t, entry, mac))) : this.caption(t, "No shortcuts match.")));
  },
};
