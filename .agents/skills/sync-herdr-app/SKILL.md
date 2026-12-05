---
name: sync-herdr-app
description: Sync upstream herdrdev/herdr-app into local master and rebase custom/main (or a named branch), run verification tests and herdr-core compatibility checks, and optionally push origin or clean-build and replace local macOS Herdr.app. Use when asked to sync, update, rebase, or rebuild the herdr-app fork from upstream.
---

# Sync `herdr-app` with upstream

Keep `master` strictly identical to `upstream/master` and replay local fork patches linearly on top of it.

## Defaults and opt-ins

- **Target branch**: `custom/main`. Leave other local feature branches untouched unless the user explicitly names them.
- **Default scope**: Steps 1–5 (sync, verify, summarize).
- **Push to `origin`**: wait for user confirmation after Step 5 unless the user's request explicitly asks to push.
- **macOS build & install (Step 6)**: run only when explicitly requested or confirmed after Step 5.

---

## Step 1 — Locate repo and preflight

1. Resolve `REPO_ROOT` (the `herdr-app` checkout):
   - If the current working directory is inside `herdr-app`, use `git rev-parse --show-toplevel`.
   - If invoked from a parent workspace (e.g. via `.agents/skills/` symlink), resolve `./herdr-app` or walk three levels up from the canonical skill directory (`../../..` from the directory containing this `SKILL.md`).
   - Run all subsequent commands from `REPO_ROOT`.
2. Confirm remotes `upstream` and `origin` exist (`git remote -v`) and branches `master` and `<target>` exist locally.
3. Confirm no git operation is in progress by checking `git rev-parse --git-path` for `rebase-merge`, `rebase-apply`, `MERGE_HEAD`, `CHERRY_PICK_HEAD`, and `REVERT_HEAD` (works in both normal checkouts and linked worktrees).
4. Inspect `git status --porcelain -uall`:
   - Any tracked change (staged, unstaged, unmerged, or dirty submodule — lines not starting with `??`): **stop immediately** and ask the user to commit, clean, or `git stash`. Never auto-stash or discard work.
   - Record untracked file paths (`??` lines, stripping the 3-char prefix). If any lie under `defaults/mods/`, `defaults/icons/`, or `defaults/frame/` (for example `gpui-kit.d.ts` or `jsconfig.json`), note that `build.rs` embeds every file in those directories during in-tree builds; leave them untouched and surface the warning in Step 5.
5. Record `ORIG_BRANCH=$(git branch --show-current)`, `OLD_MASTER=$(git rev-parse master)`, and `OLD_SUBMODULE=$(git rev-parse "<target>:vendor/ghostty" 2>/dev/null || true)`.

*Done when*: `REPO_ROOT`, remotes, branches, and a clean tracked tree are confirmed.

---

## Step 2 — Fetch `upstream` and `origin`

1. Try configured remotes first: `git fetch upstream master`, then `git fetch origin`.
2. If SSH fails (e.g. proxy `banner exchange` or handshake error), **leave `.git/config` untouched** and fall back to GitHub HTTPS for this run:
   - Derive `https://github.com/<owner>/<repo>.git` from `git remote get-url <remote>` (`git@github.com:owner/repo(.git)` or `ssh://git@github.com/owner/repo(.git)`).
   - Upstream: `git fetch "$UPSTREAM_HTTPS" "+refs/heads/master:refs/remotes/upstream/master"`.
   - Origin: `git fetch "$ORIGIN_HTTPS" "+refs/heads/master:refs/remotes/origin/master"`, plus `"+refs/heads/<target>:refs/remotes/origin/<target>"` only when `git ls-remote --heads "$ORIGIN_HTTPS" "<target>"` returns a ref.
3. Immediately capture `EXPECTED_ORIGIN_TARGET=$(git rev-parse --verify "refs/remotes/origin/<target>" 2>/dev/null || true)` for the Step 5 lease check (prevents background IDE fetches from silently defeating `--force-with-lease`).

*Done when*: `refs/remotes/upstream/master` and existing `refs/remotes/origin/*` refs reflect live remotes, and `EXPECTED_ORIGIN_TARGET` is recorded.

---

## Step 3 — Fast-forward `master`, back up and rebase `<target>`, sync submodule

1. Advance local `master` strictly fast-forward to `upstream/master` (never reset or force `master`):
   - If currently on `master`: `git merge --ff-only upstream/master`.
   - Otherwise: `git fetch . refs/remotes/upstream/master:refs/heads/master`.
   - If non-fast-forward or refused because `master` is checked out in another worktree, **stop** and report the cause.
2. If `git merge-base --is-ancestor master <target>` succeeds, `<target>` already includes `upstream/master`: ensure `<target>` is checked out (`git checkout <target>`), skip backup and rebase, check the submodule below, and continue to Step 4.
3. **Merge-commit guard**: run `git rev-list --merges master..<target>`. If non-empty, **stop** and ask whether to preserve merges (`--rebase-merges`) or abort—plain `git rebase` flattens merge commits.
4. **Untracked collision check**: intersect captured untracked paths with `git ls-tree -r --name-only master`. If any path collides, **stop** and list the colliding files.
5. **Conflict preview**: run `git merge-tree --write-tree master <target>` (requires Git >= 2.38; exit code `1` means conflicts were found, not a command error) as an approximate preview of likely conflicting files before changing refs.
6. **Backup branch**: create a local backup branch before rebasing:
   - Name: `<target>-pre-sync-<YYYYMMDD>` (append `-<HHMMSS>` if that ref already exists).
   - Run `git branch "$BACKUP" <target>`. Keep backup branches permanently; never auto-delete them.
   - Note: because this `SKILL.md` lives on `custom/main`, the file disappears from the working tree while `git rebase` replays commits onto `master`. Keep these rules in context, or re-read via `git show "$BACKUP:.agents/skills/sync-herdr-app/SKILL.md"` if needed mid-rebase.
7. **Rebase**: `git checkout <target> && git rebase master`.
   - *Mechanical conflicts* (adjacent imports, list/doc additions, minor signature updates where custom intent is clear): resolve while preserving custom intent, stage, `git rebase --continue`, and record every resolved file and change for Step 5.
   - *Semantic or ambiguous conflicts*: **stop immediately** with rebase paused, show the conflicting files and hunks, and let the user decide whether to resolve together or roll back (`git rebase --abort` or `git reset --hard "$BACKUP"`, restoring `$ORIG_BRANCH` if different).
8. **Submodule (`vendor/ghostty`)**: if `git rev-parse HEAD:vendor/ghostty` differs from `OLD_SUBMODULE`, or `git submodule status vendor/ghostty` starts with `-` or `+`, run `git submodule update --init --depth 1 vendor/ghostty` (if SSH fails, retry with `git -c url."https://github.com/".insteadOf=git@github.com: submodule update --init --depth 1 vendor/ghostty` without editing `.git/config`).

*Done when*: `master == upstream/master`, `<target>` is cleanly rebased onto `master` with a recorded backup branch, and `vendor/ghostty` matches `HEAD`.

---

## Step 4 — Verify

1. **Resolve `ZIG`**:
   - Read `minimum_zig_version` from `vendor/ghostty/build.zig.zon` and extract its `<major>.<minor>`. Match that same `<major>.<minor>` series (`>= minimum_zig_version`; newer minor series often break `ghostty`).
   - Prefer `$ZIG` or `zig` on `PATH` when `zig version` matches; otherwise probe version-manager installs via `$HOME` (never hardcode a username), such as `$HOME/.local/share/mise/installs/zig/<major>.<minor>*/zig`, `$HOME/.asdf/installs/zig/<major>.<minor>*/zig`, and `/opt/homebrew/opt/zig*/bin/zig`, verifying each candidate with `<zig> version`.
   - If no compatible Zig is found, **stop** and report the required version.
2. **Rust tests**: run `ZIG="$ZIG_BIN" cargo test --locked -p herdr-app`.
   - If upstream changes or conflict resolutions touched `crates/herdr-shell` or `api/`, also run `cargo test --locked -p herdr-shell` and/or `bun test scripts/api-lock.test.ts`.
3. **Targeted `bun test`**: inspect `git diff --name-only master..<target>` and run every matching `scripts/*.test.ts` for touched `defaults/` or `docs/` areas (for example `defaults/frame/settings/` → `bun test scripts/settings.test.ts`).
4. **Lockfile drift check**: inspect `git diff --stat master..<target> -- Cargo.lock`. If custom commits did not change `Cargo.toml` dependencies, flag any `Cargo.lock` diff as unexpected drift.
5. **`herdr-core` (`hc`) compatibility check**:
   - Read minimum core semver from `distribution/core-version` and `GENERATION` from `src/hc.rs`.
   - Check installed `hc --version` (on `PATH` or `$HOME/.local/bin/hc`). If `hc` is missing, older than `distribution/core-version`, or incompatible, warn and recommend running `hc update`.

*Done when*: every check ran and all pass/fail results and warnings are collected.

---

## Step 5 — Report and push `origin`

1. Summarize concisely:
   - Upstream delta (`OLD_MASTER..master`: commit count and highlights).
   - Backup branch name, rebased `<target>` commits (`master..<target>`), and any resolved conflicts.
   - Verification results (Rust tests, `bun test`, `vendor/ghostty`, `Cargo.lock`, `hc` compatibility, and any untracked `defaults/` warning).
2. **Confirmation gate**:
   - If any Step 4 test failed, do not push; report failures and stop.
   - If the user did not explicitly request pushing in their invocation, stop here and ask whether to push `origin/master` + `origin/<target>` and/or proceed to Step 6.
3. **Push** (only after explicit request or user confirmation):
   - Push `master` without force: `git push origin master`. Never force-push `master`.
   - Push `<target>` using the Step 2 lease OID so background fetches cannot bypass the guard: `git push --force-with-lease="refs/heads/<target>:${EXPECTED_ORIGIN_TARGET}" origin "<target>"` (an empty `$EXPECTED_ORIGIN_TARGET` asserts new branch creation and refuses to overwrite an unexpected remote branch).
   - On SSH failure, fall back to `$ORIGIN_HTTPS` without editing `.git/config`:
     - `git push "$ORIGIN_HTTPS" refs/heads/master:refs/heads/master`
     - `git push --force-with-lease="refs/heads/<target>:${EXPECTED_ORIGIN_TARGET}" "$ORIGIN_HTTPS" "refs/heads/<target>:refs/heads/<target>"`
     - Refresh local tracking refs: `git fetch "$ORIGIN_HTTPS" "+refs/heads/master:refs/remotes/origin/master" "+refs/heads/<target>:refs/remotes/origin/<target>"`.
4. If Step 6 is not running and `$ORIG_BRANCH` was non-empty and differed from `<target>`, switch back to `$ORIG_BRANCH` and note it in the report.

*Done when*: requested remote refs are updated and confirmed, or the user declined pushing.

---

## Step 6 (Optional) — Clean macOS build and `Herdr.app` replacement

Execute only on macOS (`uname -s == Darwin`) when explicitly requested or confirmed after Step 5.

1. **Isolated release build**:
   - Create a staging directory `STAGE=$(mktemp -d "${TMPDIR:-/tmp}/herdr-app-build-XXXXXX")` and add a detached worktree at `WT="$STAGE/worktree"`: `git worktree add --detach "$WT" "<target>"`.
   - Confirm `$REPO_ROOT/vendor/ghostty/build.zig.zon` exists, replace empty `$WT/vendor/ghostty` with a symlink to `$REPO_ROOT/vendor/ghostty` (`crates/ghostty-sys/build.rs` places Zig build artifacts under Cargo's `OUT_DIR`, keeping the main checkout clean).
   - Build inside `$WT` and resolve the actual artifact path from Cargo JSON output (some host Cargo wrappers ignore `CARGO_TARGET_DIR` and always write to `./target`):
     `REL_BIN=$(cd "$WT" && unset HERDR_APP_RELEASE HERDR_RELEASES_URL && ZIG="$ZIG_BIN" cargo build --release --locked --bin herdr-app --message-format=json | python3 -c 'import sys,json; [print(d["executable"]) for d in map(json.loads, sys.stdin) if d.get("reason")=="compiler-artifact" and d.get("executable")]')`
   - **Keep `HERDR_APP_RELEASE` and `HERDR_RELEASES_URL` unset** so the built-in self-updater stays disabled and cannot overwrite this fork with official releases.
   - Verify binary freshness before packaging: confirm `otool -l "$REL_BIN"` `LC_UUID` differs from the currently installed `Herdr.app` (when the commit changed), and inspect binary bytes via Python (`Path(rel_bin).read_bytes()`) rather than `strings | grep -q` under `set -o pipefail` (which can fail with SIGPIPE `141`). If untracked files existed under `defaults/mods/`, `defaults/icons/`, or `defaults/frame/` in `$REPO_ROOT`, confirm none of their relative paths appear in `$REL_BIN`.
   - Always clean up on exit (even on build failure): `git worktree remove --force "$WT"`, `git worktree prune`, and `rm -rf "$STAGE"`.
2. **Resolve target `.app` location**:
   - If `$HOME/.local/bin/herdr-app` is a symlink ending in `/Contents/MacOS/Herdr`, use its enclosing `.app`.
   - Else if `/Applications/Herdr.app` exists, use `/Applications/Herdr.app`.
   - Else use `$HOME/Applications/Herdr.app`.
3. **Package and sign**:
   - Read the macOS bundle structure and `Info.plist` template from `scripts/package` (do not invoke `scripts/package` directly because it sets `HERDR_APP_RELEASE=1`).
   - Assemble `$STAGE/Herdr.app` with `$REL_BIN` (`Contents/MacOS/Herdr`), `assets/icons/Herdr.icns`, `LICENSE`, `THIRD-PARTY-NOTICES`, and `Contents/Info.plist` populated with `version` from `Cargo.toml`.
   - Preserve `LSEnvironment:PATH` from the existing installed `Info.plist` if present; otherwise set it via `/usr/libexec/PlistBuddy` to `$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin`.
   - Ad-hoc sign and verify: `codesign --force --sign - "$STAGE/Herdr.app"` and `codesign --verify --deep --strict "$STAGE/Herdr.app"`.
4. **Backup and replace**:
   - If the target `.app` exists, move it into `$HOME/backups/<YYYY-MM-DD>-herdr-app/` (if that batch directory already exists, use `<YYYY-MM-DD>-<HHMMSS>-herdr-app/`) mirroring its parent path (e.g. `Applications/Herdr.app`), and write `MANIFEST.md` in that batch directory recording original path, previous/new version and commit, and the exact rollback `mv` command.
   - Install `$STAGE/Herdr.app` into the target location using `ditto` (safe across volumes) or `mv` on the same volume; if installation fails, immediately restore the backed-up `.app` and stop.
   - Launcher symlink (`$HOME/.local/bin/herdr-app`): update with `ln -sfn "<target-app>/Contents/MacOS/Herdr" "$HOME/.local/bin/herdr-app"` only if the path does not exist or is already a symlink; if it is a regular file or wrapper script, leave it untouched and warn the user.
   - Register the bundle with `/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "<target-app>"`, and restore `$ORIG_BRANCH` if it differed from `<target>`.
5. **Running process safety**:
   - **Never kill or signal a running Herdr process.** Check `pgrep -fl "Herdr.app"`; if running, remind the user to quit (`Cmd+Q`) and reopen manually, and note that ad-hoc re-signing may require re-confirming macOS privacy permissions.

*Done when*: the signed `Herdr.app` passes `codesign --verify`, replaces the target with a documented backup in `~/backups/`, temporary worktree/staging directories are removed, and any running-process notice is reported.
