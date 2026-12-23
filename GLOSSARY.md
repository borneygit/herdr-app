# Orbit desktop

Orbit is a native GPUI desktop client for `herdr-core`. Its CLI is `orbit` and its macOS bundle is `Orbit.app`. The Cargo package and crate are named `herdr-app`. The repository is a thin fork of `herdrdev/herdr-app` on `custom/main`. Cross-project terms such as **Sealed Mode** and **IDEA Suite** are defined in `../GLOSSARY.md`.

## Language

**Workspace Source**:
The single origin from which Orbit resolves layouts, themes, mods, icons, and file-watch eligibility — either the compile-time embedded **IDEA Suite** in **Sealed Mode** or the user's configuration directory on disk.
_Avoid_: asset loader, sealed check, config reader

**Keymap**:
The canonical set of scoped keyboard bindings, normalized key chords, platform display labels, and resolved actions compiled from user or shipped key configuration.
_Avoid_: shortcut parser, keys validator, binding map

**Pane Presentation**:
The mutually exclusive visual state currently shown inside a terminal pane — its own terminal, a temporarily swapped terminal, or an in-place view mod — while the underlying terminal remains attached.
_Avoid_: pane mode, pane swap state, chat overlay

**Browser Surface**:
The window-level integration that binds embedded native browser views, slot geometry, focus synchronization, and transient browser state to the app's layout slots without exposing browser internals to the window or control socket.
_Avoid_: browser glue, webview wrapper, browser widget

**Notch Island**:
The macOS top-edge live activity surface integrated around the display notch (or centered as a floating pill on notchless screens) that aggregates active workspace parent agents and their live sub-agents, expanding on hover and peeking automatically only when an agent is blocked while the app is not frontmost.
_Avoid_: dynamic island, toast popup, floating bar, status widget
