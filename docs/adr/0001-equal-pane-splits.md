# Equal-weight same-axis pane splits and proportional close

Upstream `herdr-app` splits a pane along an existing `Row`/`Column` axis by halving only the target pane's weight and returns a closed pane's weight to its immediately preceding sibling. When `zz` or a user creates several siblings in sequence (for example 4–5 agents stacked in one column), panes shrink geometrically (`1/2, 1/4, 1/8, 1/16`) and closing a trailing pane leaves uneven splits (`1/3, 2/3`).

On `custom/main`, `Node::split` instead resets all non-`Size::Px` children in the reused same-axis container to equal weight (`size: None`), `remove_inner` drops the removed child without adding its weight onto a single neighbor (preserving equal shares for equal containers and relative ratios for manually resized siblings), and `pane.equalize` recursively resets all split containers in a tab's `root` to equal weight.

## Considered Options

- **Equalize only in `adopt_layout`**: Rejected because manual repeated splits (`pane.split`) would still shrink geometrically and diverge from automatic agent splits.
- **Preserve prior manual ratios on same-axis split (`new = 1/N`, shrink existing proportionally)**: Rejected because it leaves existing skewed layouts uneven on subsequent splits and adds floating-point drift; resetting non-`Px` children to `None` is simpler and keeps `mirror.rs` documents clean.
- **Automatic 2D grid layout for many siblings**: Deferred to keep this thin fork minimal and avoid complex grid collapse/focus semantics (see workspace ADR-0001).

## Consequences

- Upstream tests asserting "new pane takes half of target's share" and "closing a split gives its share back to the pane it came from" are intentionally replaced by equal-split and proportional-close tests; preserve this behavior when rebasing onto `upstream/master`.
- `pane.equalize` adds a local app command, Command Palette entry, macOS menu item, and default bindings (`cmd-ctrl-=` on macOS, `ctrl-alt-=` on Linux/Windows) without changing `mirror.rs` schemas or the locked Mod API (`defaults/herdr.d.ts`, `api/`).

## Amendment: Column cap for adopted sibling panes

On `custom/main`, `adoption_split_target` caps each adopted sibling column at `MAX_ADOPTED_PANES_PER_COLUMN = 3` panes. When a parent spawns a 4th sibling in the same tab (or when siblings land in a dedicated overflow tab), adoption opens a new column to the right (`Axis::Row` on the full column container) instead of stacking indefinitely into one tall column, and backfills the first column with fewer than 3 panes when earlier panes close. Cross-tab overflow capacity remains orchestrated via `herdr.tab` labels so `mirror.rs` schemas and multi-screen adoption determinism stay unchanged.
