import { div } from "gpui-kit";
import { h_flex, v_flex } from "gpui-base";
import { appHome, exec, notify } from "herdr";

const NODE_CANDIDATES = ["node", "/opt/homebrew/bin/node", "/usr/local/bin/node"];

export const hooksPage = {
  hookManagerScript() {
    return `${appHome()}/integrations/hook-manager.mjs`;
  },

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
  },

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
  },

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
  },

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
  },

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
  },
};
