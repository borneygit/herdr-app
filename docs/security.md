# Security and privacy

## Mods have your access

A mod is trusted JavaScript running inside Orbit. It can run programs with your environment, fetch URLs and read files.
The built-in file API limits writes to the app home, but a mod can run a program to write elsewhere. That is not a security boundary.
Mods can also run programs on connected machines.

There is no permission prompt for each program or network request. Read a mod before installing it, and treat it like a shell script you would run yourself.
Layouts can load mods. Check those references too.

## What stays on disk

The default app home is `~/.config/orbit`, including on macOS and Windows (under your user home).
`XDG_CONFIG_HOME` changes the config root. `ORBIT_HOME` selects an app home directly and takes precedence.

This folder holds your settings, keys, layouts, mods, generated agent guide and API types.
It also holds mod data, shared state, window positions, this screen's focus and zoom, update notes and cached media, and telemetry while enabled.
Mods may store sensitive data here. Orbit does not encrypt this folder.
The [installed guide's file map](../defaults/AGENTS.md#the-files) explains the files.

Spaces, tabs and splits are stored in each machine's core document, not in the app home.
Terminals and their output belong to [herdr-core](https://github.com/herdrdev/herdr-core).
Removing the app home does not stop the core or erase its data.

The app exposes a local control socket in its home so agents can inspect and drive the window.
Treat access to that home as access to the window and its commands.
Remote connections use SSH through the core.

## Updates and signing

In-app release checks are off by default. To enable them, set `ORBIT_RELEASES_URL` to a release server in Orbit's launch environment. Installed releases verify a downloaded update's SHA-256 checksum against the configured server's release manifest before unpacking it.
With a server configured, Automatic checks hourly and applies the downloaded update on quit. Notify only checks hourly and downloads on request. Off checks only on request. In Notify only and Off, a staged update applies when you choose Restart to update. Set `ORBIT_NO_UPDATE=1` to disable in-app checks and updates even with a server configured.
On macOS, Finder and Dock launches don’t inherit shell environment variables. Set `"updates": "off"` in `settings.json` to turn off automatic checks and updates when a server is configured for a GUI install, including Homebrew casks.
Source builds do not update themselves. Core updates run through the herdr-core updater. Orbit starts a core update automatically only in Automatic mode after an app update.

A checksum from the same service detects a damaged download; it is not an independent signature on the manifest.
The app does not verify a separate cryptographic signature on update manifests.

The release pipeline supports Apple Developer ID signing on macOS and Azure artifact signing on Windows when their credentials are configured.
Without them, packages can be unsigned or ad hoc signed.
On macOS the installer and updater verify certificate-signed bundles and preserve their signatures.
On macOS, Orbit also checks the `dev.herdr.core` signing identity before completing a standalone herdr-core upgrade into a signed bundle.
Apple notarization is tested separately; it is not required for publishing a release.
Do not assume every download is notarized or signed.

## Telemetry

Telemetry uploads are **off by default**. Orbit collects locally by default and sends a daily report with a random install ID only when collection is enabled and `ORBIT_TELEMETRY_URL` explicitly selects an endpoint.
Reports include app and core versions, OS and architecture, bucketed usage time and counts, known agent names, built-in layout names, mod counts, app command names, and fixed event counters.
Custom layout names become `custom`; custom mod names are not sent.
Terminal text, prompts, file contents, folder paths and free-text names are not included.

Turn it off in **Settings → Privacy**. That page also lets you inspect the report.
Or set this field in your existing `settings.json`:

```json
{
  "telemetry": false
}
```

Turning it off deletes the local install ID and unsent reports. It cannot recall reports already sent.
For one run, set `DO_NOT_TRACK=1` or `ORBIT_TELEMETRY=0`. CI environments disable collection too.

Telemetry being off does not stop update checks, mod network requests or feedback you choose to send.
Feedback requires `ORBIT_FEEDBACK_URL` and a draft you review and choose to send. It honors `DO_NOT_TRACK=1` and `ORBIT_TELEMETRY=0`.

[Back to Orbit](../README.md)
