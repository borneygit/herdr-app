import { div, svg } from "gpui-kit";
import { h_flex, v_flex, InputState, Input } from "gpui-base";
import { layout, shared, appHome, readTextFile, writeTextFile, notify, window, commands, defaultKeysText, validateKeysText, normalizeKeyChord, captureKeystroke, cancelKeystrokeCapture } from "herdr";
import { buildScopePills, computeOverrides, diagnoseLayoutBindings, filterShortcuts, parseKeysConfig, findChordConflicts, patchKeysText, resetLayoutOverrides, collectLayoutIndex } from "../shortcuts.js";

const SHORTCUT_TYPES = {
  command: "Command", object: "Command with arguments", send: "Send text", mod: "Mod command",
  terminal: "Terminal passthrough", reserved: "Locked · System shortcut", unknown: "Invalid action",
};

export const keyboardPage = {
  initKeyboard() {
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
  },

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
  },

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
  },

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
  },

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
  },

  removeShortcut(entry, cx) {
    if (this.shortcutSaving || this.shortcutConfig?.locked || entry.locked) return;
    try {
      this.shortcutWrite(patchKeysText(this.shortcutRaw, { scope: entry.scope, oldKeys: entry.keys, keys: entry.keys, remove: true }, normalizeKeyChord), cx, "Shortcuts not saved", false, false, () => {
        delete this.shortcutEdits[`${entry.scope}:${entry.keys}`];
      });
    }
    catch (error) { notify({ title: "Cannot remove shortcut", body: String(error?.message ?? error), level: "error" }); }
  },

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
  },

  shortcutDraftConflict(entry, draft, normalized) {
    const conflicts = findChordConflicts(this.shortcutConfig.entries, draft.scope, normalized, entry.isNew ? undefined : entry.keys);
    if (!conflicts.length) return null;
    const summary = conflicts.map((item) => item.actionInfo?.command ? `${item.keys} (${item.actionInfo.command})` : item.keys).join(", ");
    return { conflicts, message: `Conflicts with ${summary} in ${draft.scope}` };
  },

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
  },

  stopShortcutCapture(cx, notifyBackend = true) {
    const active = this.shortcutCapturing !== null;
    this.shortcutCaptureSeq = (this.shortcutCaptureSeq ?? 0) + 1;
    this.shortcutCapturing = null;
    if (notifyBackend && active && typeof cancelKeystrokeCapture === "function") {
      cancelKeystrokeCapture();
    }
    if (active) cx?.notify();
  },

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
  },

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
  },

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
  },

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
    const inputWrap = (el, grow = false) => (grow ? div().flex_1().min_w(0) : div().w_full())
      .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
      .child(el);
    return v_flex().id(`st-keys-editor-${entry.scope}-${entry.keys}`)
      .mx(14).mb(12).mt(2).p(12).gap(10).rounded(8).border_1().border_color(t.border).bg(t.background)
      .when(Boolean(draft.scopeInput), (el) => el.child(v_flex().gap(4)
        .child(fieldLabel("Scope"))
        .child(inputWrap(inputStyle(Input.new(draft.scopeInput).id("st-keys-edit-scope").w_full())))))
      .child(v_flex().gap(4)
        .child(fieldLabel("Shortcut"))
        .child(h_flex().w_full().gap(6).items_center()
          .child(inputWrap(inputStyle(Input.new(draft.keysInput).id("st-keys-edit-key").w_full(), capturing), true))
          .child(div().id("st-keys-record-key").h(32).px(11).rounded(6).border_1()
            .border_color(capturing ? t.accent : t.border)
            .bg(capturing ? t.accent : t.raised)
            .text_size(12).font_medium()
            .text_color(capturing ? t.accent_foreground : t.foreground)
            .flex().items_center().cursor_pointer()
            .when(!capturing, (el) => el.hover((st) => st.bg(t.hover)))
            .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
            .on_click((_event, cx) => this.startShortcutCapture(entry, key, cx))
            .child(capturing ? "Stop recording" : "Record key")))
        .when(Boolean(draft.label && draft.keys !== entry.keys), (el) => el.child(div().id("st-keys-edit-label").text_size(11.5).text_color(t.muted).child(draft.label)))
        .when(capturing, (el) => el.child(div().id("st-keys-recording-hint").text_size(11.5).text_color(t.accent)
          .child("Listening for keystroke… press Esc to cancel, or click input to type."))))
      .child(v_flex().gap(4)
        .child(fieldLabel("Action"))
        .child(inputWrap(inputStyle(Input.new(draft.actionInput).id("st-keys-edit-action").w_full()))))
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
  },

  resetLayoutShortcuts(activeLayout, cx) {
    if (this.shortcutConfig?.locked || this.shortcutRaw === undefined) return;
    try { this.shortcutWrite(resetLayoutOverrides(this.shortcutRaw, activeLayout), cx, "Layout shortcuts not reset"); }
    catch (error) { notify({ title: "Cannot reset layout shortcuts", body: String(error?.message ?? error), level: "error" }); }
  },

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
  },

  newShortcut(t, cx) {
    if (this.shortcutSaving) return;
    this.shortcutNew = true;
    this.openShortcutEditor({
      scope: "global", keys: "", rawAction: "app.help", actionInfo: { command: "app.help", type: "command" }, locked: false, isNew: true,
    }, cx);
  },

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
  },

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
        .child(h_flex().w_full().h(36).pr(5).gap(8).items_center().rounded(8).border_1()
          .border_color(searchingByKey || this.shortcutSearchFocused ? t.accent : t.border)
          .bg(t.background)
          .child(h_flex().id("st-keys-search-field").flex_1().min_w(0).h_full().pl(10).gap(8).items_center().cursor_text()
            .on_mouse_down("left", (_e, cx) => {
              if (!this.shortcutSearchFocused) this.shortcutInput.focus();
              cx.stop_propagation();
            })
            .child(svg("mods/workspace-chrome/search.svg").size(14).flex_none().text_color(t.dim))
            .child(Input.new(this.shortcutInput).flex_1().min_w(0).h_full().text_size(13).text_color(t.foreground)))
          .when(Boolean(query), (el) => el.child(div().id("st-keys-search-clear").px(6).py(2).rounded(4).text_size(12).text_color(t.muted)
            .cursor_pointer().hover((st) => st.bg(t.hover).text_color(t.foreground))
            .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
            .on_click((_event, cx) => { this.shortcutInput.set_value(""); cx.notify(); }).child("×")))
          .child(div().id("st-keys-search-record").px(9).py(4).rounded(6).cursor_pointer().text_size(12).font_medium()
            .when(searchingByKey, (el) => el.bg(t.accent).text_color(t.accent_foreground))
            .when(!searchingByKey, (el) => el.bg(t.surface).border_1().border_color(t.border).text_color(t.muted).hover((st) => st.bg(t.hover).text_color(t.foreground)))
            .on_mouse_down("left", (_e, cx) => cx.stop_propagation())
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
  },
};
