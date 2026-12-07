# Keep upstream layout persistence split across `window.rs` and `mods.rs`

Layout loading, fingerprinting, cloning, and `.state/` click merging currently span `src/window.rs`, `src/mods.rs`, `src/layout.rs`, `src/layout_sync.rs`, and `src/settings.rs`. We deliberately keep this upstream layout I/O split in place rather than extracting a downstream `LayoutRepository` module on `custom/main`, because moving large upstream sections out of `window.rs` and `mods.rs` creates high merge-conflict overhead whenever rebasing onto `upstream/master` (see workspace ADR-0001).

## Considered Options

- **Extract a downstream `LayoutRepository` module**: Rejected for `custom/main` because layout persistence is primarily upstream code rather than a fork customization; isolating **Sealed Mode** reads behind **Workspace Source** captures the fork-specific benefit without fighting upstream merges.
- **Upstream the extraction first**: Remains viable if contributed to `herdrdev/herdr-app`, at which point this decision can be revisited.
