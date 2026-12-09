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

Execute only on macOS for an explicitly authorized install. Pin the verified target commit (`git rev-parse "<target>^{commit}"`). Resolve the destination from the launcher symlink ending in `/Contents/MacOS/Herdr`, else an existing `/Applications/Herdr.app`, else `$HOME/Applications/Herdr.app`. Confirm the commit, destination, replacement impact and backup/rollback with the user **before** they quit the app. Installation does not authorize pushing, quitting Herdr or editing personal configuration.

1. **Build and stage while Herdr can still be running.**
   - Create a private staging directory and a detached worktree at the pinned commit. Link its empty `vendor/ghostty` directory to the clean, initialized submodule at the exact pinned revision. Stop on a mismatch.
   - Check the target source supports the compile-time `HERDR_DISABLE_UPSTREAM_UPDATE` and runtime `HERDR_APP_NO_UPDATE` guards. If either is missing, report the unsupported guard rather than promising update protection. In the worktree run:
     ```sh
     unset HERDR_APP_RELEASE HERDR_RELEASES_URL
     HERDR_DISABLE_UPSTREAM_UPDATE=1 ZIG="$ZIG_BIN" cargo build --release --locked --bin herdr-app --message-format=json > "$STAGE/build.jsonl"
     ```
     Check the exit code and select the `herdr-app` executable from Cargo's `compiler-artifact` records, not a guessed `target/release` path. If Step 1 found untracked embedded assets, check their relative paths are absent with `Path(rel_bin).read_bytes()`.
   - Assemble the app using the pinned `scripts/package` plist template and resources (icon, `LICENSE`, `THIRD-PARTY-NOTICES`), not the release packaging command. Preserve the installed `LSEnvironment:PATH` or use `$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin`. Set the plist string `LSEnvironment:HERDR_APP_NO_UPDATE` to `1` **before** ad-hoc signing. This protects this build; it cannot change the updater in an already running process.
   - Record the old bundle identity (or absence), pinned commit, staged version and Mach-O UUID (`dwarfdump --uuid` for the host architecture). Sign with `codesign --force --sign -`. Verify `codesign --verify --deep --strict`, read back the plist guard, and run the staged binary with `--version` and `commands` only. Parse the JSON `name` fields: for `custom/main` check `terminal.clear`, `pane.equalize`, `pane.view` and `browser.eval`; for another target choose distinguishing commands from that commit. Record these expected names for the installed and running checks. A valid signature, matching version or total command count alone cannot distinguish the fork from an official build.

2. **Wait for the target app to quit before replacing it.** Detect the actual target executable, including when launched with arguments; do not match arbitrary processes containing “Herdr”. Never signal the app or core. If already closed, proceed immediately. Otherwise start a single detached installer with a bounded wait, closed stdin and a durable log outside staging. Verify it is waiting, give the user the log path and deadline, and ask them to press `Cmd+Q` and reopen only after `INSTALLED`; no reply in the closed UI is needed. Report `WAITING`, not installed. Recheck both process absence and the recorded destination identity immediately before the swap. On timeout or a changed destination, leave the target untouched and log why.

3. **Swap, verify on disk, then record `INSTALLED`.**
   - Reserve a unique batch in `~/backups/<date>[-<time>]-herdr-app/`, mirroring the installed path. Prepare the signed bundle on the destination volume (if copied there with `ditto`, verify the copy first). For replacement use an atomic same-volume exchange (macOS `renamex_np` with `RENAME_SWAP`); for first install rename into the still-absent destination. Retain the original intact until verification and backup succeed.
   - Repeat the staged checks **at the final path**, including exact UUID and expected command names. Keep a regular launcher file untouched and report it; for a missing or symlink launcher, ensure `$HOME/.local/bin/herdr-app` points to the installed executable. Register the verified bundle with `lsregister -f`. If verification or installation fails, restore the original bundle and launcher state (or undo only this new installation if none existed) and report failure.
   - Verify the old bundle in the backup against its recorded identity. Write `MANIFEST.md` as literal text: include paths, old/new versions and UUIDs, new commit (old commit only if known), expected commands and rollback instructions. To roll back after quitting, first move the new app to an **unused** path, then move the backup into the **absent** target. Never evaluate the rollback commands while writing the manifest: `mv` into an existing `.app` directory nests the bundle and breaks its signature.
   - Keep the backup and installer log. Remove only this task's worktree and temporary files on success, timeout or failure; transfer ownership of the staged bundle to the waiter before cleaning the build worktree. If recovery fails, keep both bundles and report their paths. Restore `ORIG_BRANCH` if needed.

4. **Verify the first manual reopen.** Until the user reopens the app, report `INSTALLED — restart not verified`. Do not launch their GUI to complete this check. After reopen, match the running executable's device/inode (`lsof -a -p <pid> -d txt`) to the installed executable (`stat -f '%d:%i'`); confirm the on-disk UUID still matches the staged UUID and `commands` still lists the expected names. `commands` describes the binary you invoked, not the running process. If identity changed, report the mismatch; do not infer which updater replaced it without evidence. Ad-hoc signing may require the user to reconfirm macOS privacy permissions.

   If a shortcut still fails on the verified fork, check its command first, then the relevant binding and context in the active app home's `keys.json` against the pinned defaults (`terminal` for `Cmd+K`, `global` for `Cmd+Ctrl+=`). Edited personal keymaps are intentionally preserved. Report a missing or conflicting binding; do not replace the file or equate command presence with a tested keystroke.

*Done when*: report `VERIFIED AFTER REOPEN` only when the live process, installed UUID and fork commands agree. Otherwise report the actual state (`WAITING`, `INSTALLED — restart not verified`, or failure) with the log or backup path needed to continue.
