# Render Notch Island via a dedicated AppKit `NSPanel` instead of a GPUI popup window

**Notch Island** needs to sit flush with the macOS physical notch above the menu bar (`constrainFrameRect:toScreen:` bypass), stay visible while `herdr-app` is inactive (`hidesOnDeactivate = false`), join all Spaces including fullscreen apps (`CanJoinAllSpaces | FullScreenAuxiliary`), and morph smoothly without stealing focus. On `custom/main`, we implement **Notch Island** as an isolated macOS-only `objc2-app-kit` `NSPanel` module (`src/notch_island/`) rather than opening a second GPUI `WindowKind::PopUp` window, because `vendor/gpui-pre-macos` hardcodes `Titled | FullSizeContentView` for popups and modifying vendored GPUI crates would increase upstream rebase burden and spawn an extra Metal/wgpu renderer pipeline for a small overlay.

## Considered Options

- **Second GPUI window (`WindowKind::PopUp` + `vendor/gpui-pre-macos` patches)**: Rejected because it requires maintaining custom patches to `vendor/gpui-pre-macos` (frame clamping, deactivation visibility, borderless transparency) and incurs a full GPUI renderer and `CADisplayLink` per window.
- **Replacing main-window toasts via a JS mod**: Rejected because mods only render inside `AppWindow`, which is invisible when Herdr is in the background or on another Space.

## Consequences

- `vendor/gpui-pre*` stays untouched and `custom/main` keeps minimal hooks in `src/window.rs` and `src/main.rs`.
- Non-macOS targets compile a zero-cost no-op stub matching `src/badge.rs`.
- Agent icons in the drawer reuse `src/programs.rs` metadata and `gpui::App::svg_renderer()` rasterized into cached `NSImage` instances rather than introducing a separate SVG dependency.
