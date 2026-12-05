# Real-run targets

Read by `/real-run`. Paths are relative to this project's git root. Secrets appear as references only, never values.

## Default target

- **Kind:** local app (macOS isolated `Herdr.app` bundle)
- **Build:** `ZIG="$HOME/.local/share/mise/installs/zig/0.16.0/bin/zig" cargo build --locked -p herdr-app --bin herdr-app` (or `--release` when verifying release behavior; resolve the binary path from `--message-format=json` and record its `otool -l ... | grep -A2 LC_UUID`).
- **Start / connect:**
  1. Never run a bare binary against `~/.config/herdr-app` or touch `/Applications/Herdr.app`.
  2. Package the built binary into an isolated ad-hoc signed bundle `/tmp/<tag>/HerdrVerify.app` (`CFBundleIdentifier=dev.herdr.app.<tag>`) with isolated `HERDR_APP_HOME=/tmp/<tag>/h`, `XDG_STATE_HOME=/tmp/<tag>/s`, and `HC_SESSION=<tag>`.
  3. When verifying custom layouts such as `idea`, copy `../herdr-mods/layouts/*`, `../herdr-mods/mods/*`, and `../herdr-mods/themes/*` into `/tmp/<tag>/h/{layouts,mods,themes}` (omitting `themes/` causes layout load errors).
  4. Launch `/tmp/<tag>/HerdrVerify.app/Contents/MacOS/<exe>` in the background with those isolated env vars and log stdout/stderr to `.scratch/<feature-slug>/evidence/<NN>/app.log`.
- **Ready when:** `env HERDR_APP_HOME=/tmp/<tag>/h XDG_STATE_HOME=/tmp/<tag>/s HC_SESSION=<tag> <bin> status` exits `0` and returns valid JSON with `"errors": []`.
- **Entry point:** Isolated `HerdrVerify.app` window driven via `<bin> do <command>` and macOS Accessibility `CGEvent` input (verify `AXIsProcessTrusted() == true`).
- **Observe with:** `<bin> shot <file.png>`, `<bin> status`, `<bin> ls`, `keys.json` / `shared.json` under `/tmp/<tag>/h/`, and Vision OCR (`VNRecognizeTextRequest`) or direct image inspection. Save `summary.md`, logs, and screenshots under `.scratch/<feature-slug>/evidence/<NN>/`.
- **Stop:**
  1. Terminate the isolated app PID (`kill "$PID"`, fallback `kill -9 "$PID"`).
  2. Stop its isolated core session and any remaining holder sockets: `hc --session <tag> server stop 2>/dev/null || true` and `pkill -f "/tmp/<tag>/" 2>/dev/null || true`.
  3. Remove `/tmp/<tag>` and confirm `pgrep -f "HerdrVerify"` and `pgrep -f "/tmp/<tag>/"` return `0` processes.

## Other targets

### Linux headless sandbox

- **Kind:** local app (Weston + Xwayland headless display)
- **Build:** `cargo build --locked -p herdr-app --bin herdr-app`
- **Start / connect:** `scripts/sandbox up`
- **Ready when:** `scripts/sandbox status` returns valid JSON
- **Entry point:** `scripts/sandbox do <command> [json]`, `click`, `key`, `type`
- **Observe with:** `scripts/sandbox shot`, `scripts/sandbox status`
- **Stop:** `scripts/sandbox down`

## Credentials

- None required for local desktop verification.

## Manual steps

- macOS Accessibility / Screen Recording permission (only if `AXIsProcessTrusted()` is `false`): grant in System Settings → Privacy & Security (script: none).
