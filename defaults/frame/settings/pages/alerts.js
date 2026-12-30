import { div } from "gpui-kit";
import { v_flex } from "gpui-base";
import { MONO } from "../ui.js";
import { playSound, run, window } from "herdr";

export const alertsPage = {
  alerts(t, cx) {
    const sounds = this.person.sounds ?? {};
    const on = sounds.enabled !== false;
    const dockBadge = this.person.dock_badge !== false;
    const notchIsland = this.person.notch_island !== false;
    const testStatus = this.testNotificationStatus;
    const file = (f) => (f ? div().font_family(MONO).child(f.split(/[\\/]/).pop()) : "Herdr's sound");
    return v_flex().w_full().gap(26)
      .child(this.group(t, "Sounds", [
        this.row(
          t,
          "Play sounds",
          "When an agent needs you, and when one finishes while you're not looking.",
          this.toggle(t, "st-sounds", on, (_e, cx) => this.change((p) => (p.sounds = { ...(p.sounds ?? {}), enabled: !on }), cx, "sounds")),
          "sounds",
        ),
        this.row(t, "An agent needs you", file(sounds.blocked), this.button(t, "st-play-blocked", "Play", () => playSound("blocked"))),
        this.row(t, "An agent finished", file(sounds.done), this.button(t, "st-play-done", "Play", () => playSound("done"))),
      ], "Want your own sounds? Ask your agent to set sounds.done and sounds.blocked in settings.json to an MP3."))
      .child(this.group(t, "Notifications", [
        this.row(
          t,
          "Show notifications",
          "Choose where Herdr shows app and agent alerts.",
          this.segmented(t, "st-notifications", [
            ["in_app", "In-app"], ["system", "System"],
          ], this.person.notifications ?? "in_app", (value, cx) => this.change((p) => {
            if (value === "in_app") delete p.notifications;
            else p.notifications = value;
          }, cx, "notifications")),
          "notifications",
        ),
        this.row(
          t,
          "Send a test notification",
          window()?.platform === "macos"
            ? "macOS may ask for permission the first time."
            : "See how a notification shows outside Herdr.",
          this.button(t, "st-test-notification", "Send", (_e, eventCx) => {
            this.testNotificationStatus = { kind: "sending", message: "Sending test notification..." };
            (eventCx ?? cx)?.notify?.();
            run("app.test_notification");
          }),
        ),
      ]).when(Boolean(testStatus), (el) => el.child(
        testStatus.kind === "error"
          ? div().mt(8).px(12).py(8).rounded(8)
            .border_1().border_color(t.blocked + "45").bg(t.blocked + "12")
            .child(this.notice(t, testStatus.message))
          : this.caption(t, testStatus.message),
      )))
      .when(window()?.platform === "macos", (el) => el.child(this.group(t, "Dock badge", [
        this.row(
          t,
          "Show agent count",
          "Show the number of agents that need you or finished while you weren't looking on the Dock icon.",
          this.toggle(t, "st-dock-badge", dockBadge, (_e, cx) => this.change((person) => {
            if (dockBadge) person.dock_badge = false;
            else delete person.dock_badge;
          }, cx, "dock_badge")),
          "dock_badge",
        ),
      ])))
      .when(window()?.platform === "macos", (el) => el.child(this.group(t, "Notch island", [
        this.row(
          t,
          "Show live activity",
          "Show active workspace agents around the top edge of the screen while they are running.",
          this.toggle(t, "st-notch-island", notchIsland, (_e, cx) => this.change((person) => {
            if (notchIsland) person.notch_island = false;
            else delete person.notch_island;
          }, cx, "notch_island")),
          "notch_island",
        ),
      ])));
  },
};
