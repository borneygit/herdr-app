# Real-run targets

Read by `/real-run`. Paths are relative to this project's git root. Secrets appear as references only, never values.

## Default target

- **Kind:** local app (macOS isolated `Orbit.app` bundle)
- **Build:** `ZIG="$HOME/.local/share/mise/installs/zig/0.16.0/bin/zig" cargo build --locked -p herdr-app --bin orbit` (or `--release` when verifying release behavior; resolve the binary path from `--message-format=json` and record its `otool -l ... | grep -A2 LC_UUID`).
- **Start / connect:**
  1. Never run a bare binary against `~/.config/orbit` or touch `/Applications/Orbit.app`.
  2. Package the built binary into an isolated ad-hoc signed bundle `/tmp/<tag>/OrbitVerify.app` (`CFBundleIdentifier=xyz.orbit.app.<tag>`) with isolated `ORBIT_HOME=/tmp/<tag>/h`, `XDG_STATE_HOME=/tmp/<tag>/s`, and `HC_SESSION=<tag>`.
  3. When verifying custom layouts such as `idea`, copy `../herdr-mods/layouts/*`, `../herdr-mods/mods/*`, and `../herdr-mods/themes/*` into `/tmp/<tag>/h/{layouts,mods,themes}` (omitting `themes/` causes layout load errors).
  4. Launch `/tmp/<tag>/OrbitVerify.app/Contents/MacOS/orbit` in the background with those isolated env vars and log stdout/stderr to `.scratch/<feature-slug>/evidence/<NN>/app.log`. For the CLI commands below, put that bundle’s `Contents/MacOS` directory first on `PATH` and use the same isolated environment.
- **Ready when:** `env ORBIT_HOME=/tmp/<tag>/h XDG_STATE_HOME=/tmp/<tag>/s HC_SESSION=<tag> orbit status` exits `0` and returns valid JSON with `"errors": []`.
- **Entry point:** Isolated `OrbitVerify.app` window driven via `orbit do <command>` and macOS Accessibility `CGEvent` input (verify `AXIsProcessTrusted() == true`).
- **Observe with:** `orbit shot <file.png>`, `orbit status`, `orbit ls`, `keys.json` / `shared.json` under `/tmp/<tag>/h/`, and Vision OCR (`VNRecognizeTextRequest`) or direct image inspection. Save `summary.md`, logs, and screenshots under `.scratch/<feature-slug>/evidence/<NN>/`.
- **Stop:**
  1. Terminate the isolated app PID (`kill "$PID"`, fallback `kill -9 "$PID"`).
  2. Stop its isolated core session and any remaining holder sockets: `hc --session <tag> server stop 2>/dev/null || true` and `pkill -f "/tmp/<tag>/" 2>/dev/null || true`.
  3. Remove `/tmp/<tag>` and confirm `pgrep -f "OrbitVerify"` and `pgrep -f "/tmp/<tag>/"` return `0` processes.

## Other targets

### Linux headless sandbox

- **Kind:** local app (Weston + Xwayland headless display)
- **Build:** `cargo build --locked -p herdr-app --bin orbit`
- **Start / connect:** `scripts/sandbox up`. Use `ORBIT_SANDBOX` to name the isolated instance and `ORBIT_BIN` to select another executable.
- **Ready when:** `scripts/sandbox status` returns valid JSON
- **Entry point:** `scripts/sandbox do <command> [json]`, `click`, `key`, `type`
- **Observe with:** `scripts/sandbox shot`, `scripts/sandbox status`
- **Stop:** `scripts/sandbox down`

## Credentials

- None required for local desktop verification.

## Manual steps

- macOS Accessibility / Screen Recording permission (only if `AXIsProcessTrusted()` is `false`): grant in System Settings → Privacy & Security (script: none).
