This release was prepared by an AI agent (OpenHands) on behalf of SSIT2051.

## Rotrix 0.2.1

Linux installs without unpacking a tarball: this release adds an AppImage, a
`.deb` and an `.rpm` alongside the existing archives, and every other platform
keeps what 0.2.0 shipped.

### Installers

| File | Use |
| --- | --- |
| `rotrix-0.2.1-x86_64.AppImage` | `chmod +x` and run; nothing is installed |
| `rotrix_0.2.1_amd64.deb` | `sudo apt install ./rotrix_0.2.1_amd64.deb` |
| `rotrix-0.2.1-1.x86_64.rpm` | `sudo dnf install ./rotrix-0.2.1-1.x86_64.rpm` |
| `SHA256SUMS` | checksums for the three above |

All three come from `scripts/package/linux.sh` and hold the same four binaries,
a `.desktop` entry (`Network;FileTransfer;P2P`, magnet and torrent MIME types),
the 512 px icon in `hicolor`, and the licence, README and third-party notices in
`/usr/share/doc/rotrix`. The AppImage `AppRun` starts the native WebKitGTK
window when `libwebkit2gtk-4.1` is present and otherwise falls back to the
browser shell, so the file launches on machines without WebKit.

### Verification

- A new `packaging` CI job builds the three installers on every push, asserts
  the `.deb` carries `/usr/bin/rotrix-desktop-webview` and the `.rpm` carries
  the desktop entry, boots the AppImage headless and requires `/healthz` plus
  the dashboard page, then uploads them as build artefacts.
- Locally: AppImage extracted and run (`{"version":"0.2.1","ok":true}`,
  `<title>Dashboard · Rotrix</title>`), the `.deb` unpacked and `rotrixd`
  started from it, `rpm -qpl` listing checked.
- The tarball, Windows zip and both macOS archives are unchanged in content
  from 0.2.0 apart from the version string.

## Rotrix 0.2.0

The first release that carries everything since the initial port: a pure-Rust
BitTorrent engine, media extraction, the tray, download-source admission, the
HLS and DASH manifest readers, and a CI gate that opens the real window on
Windows and macOS.

### Since 0.1.0

- **BitTorrent in Rust.** Magnets, torrent files and metalinks run on an
  in-process engine with Motrix's tracker plans applied; `aria2c` is no longer
  the torrent path. NAT discovery and port mapping are ported alongside it.
- **Media extraction.** URL classification, the yt-dlp resolver and its settings
  are ported from `src/core/media/*`, and the built-in engine now downloads an
  HLS manifest itself: master playlist, variant, init segment and every media
  part in order, honouring byte ranges.
- **HLS and DASH readers.** `rotrix_core::hls` and `rotrix_core::dash` port
  `hls-parser.ts` and `dash-parser.ts`, including fMP4 init segments, AES-128
  explicit and sequence IVs, `METHOD=NONE`, byte-range accumulation, the live
  guard, `SegmentTemplate` with timeline or duration, `SegmentList`,
  `SegmentBase`, BaseURL hierarchies, bandwidth selection and the dynamic/DRM
  guards.
- **Download-source admission.** `analyzeDownloadSource` plus the mirror-list
  admission rules, with the magnet identity rules from `@motrix/torrent`.
- **The tray.** Policy, speed labels, speedometer artwork and the menu, checked
  against Motrix's own rendering.
- **Plugins removed.** Motrix's third-party plugin host is gone on purpose; the
  two registry channels a plugin-free build still serves are answered.
- **The RPC surface is complete** for a plugin-free build: 112 commands, 65
  queries and 71 events, plus 27 locales and 2,633 en-US keys.
- **CI opens the GUI.** The Windows and macOS jobs launch `rotrix-desktop`,
  wait for the tao window and the wry webview to exist, screenshot the desktop,
  assert the image is not empty and upload it as an artefact.

### Verification for this release

- Unit and integration tests: `cargo test --workspace` (211 tests).
- Contract parity: 7,753 cases diffed against Motrix's own TypeScript, including
  102 download-source URLs, 12 mirror lists, 20 HLS playlists through both
  readers and 15 DASH manifests.
- 334 recorded HTTP cases replay with no drift.
- `scripts/gate.sh` (fmt, clippy, tests, parity, recorded replay, rust-anything
  gate) is green, and GitHub CI is green on `rust`, `tray`, `parity`, `windows`
  and `macos`.
- The published Linux tarball was downloaded again, its sha256 checked against
  the published `.sha256`, and used: `rotrixd` booted (`"version":"0.2.0"`), a
  1 MiB file was added through `rotrix add` and its sha256 matched the source.
- This release ships four archives: Linux x86_64, Windows x86_64 and macOS on
  both arm64 and x86_64.

### Still not ported

The NAS operator admin screens answer `501 notPorted`, the format-picker overlay
does not prompt, DASH segments are planned but not fetched, AES-128 HLS is left
to yt-dlp, and the UI has not been pixel-compared with Motrix. `docs/parity.md`
records precisely what is checked.

## Rotrix 0.1.0

Motrix rebuilt in Rust: one engine, one HTTP/RPC surface and one Leptos UI, with
no Electron and no Node runtime.

![Dashboard](https://raw.githubusercontent.com/SSIT2051/rotrix/v0.1.0/docs/screenshots/dashboard.png)

### What is inside

| Binary | What it does |
| --- | --- |
| `rotrixd` | the engine plus the JSON-RPC and REST server |
| `rotrix` | terminal client (`add`, `list`, `pause`, `resume`, `remove`, `watch`) |
| `rotrix-desktop` | local server plus the UI in your default browser |
| `rotrix-desktop-webview` | the same in a native window (WebKitGTK / WebView2) |

Downloads run on reqwest with real HTTP, redirects, ranges, retries, speed
limits, scheduled windows and resumable `.part` files. BitTorrent, magnet links
and metalink go through `aria2c` when it is installed, which is how Motrix did
it. Everything else Motrix offered over its RPC channel answers here too:
sessions, task history, engine options, directory preferences, trackers,
notifications, update checks, filesystem browsing and the desktop helpers.

### Verification

- 7,258 contract cases are diffed against Motrix's own TypeScript modules.
- 334 recorded HTTP cases replay with no drift.
- `cargo test --workspace`: 79 tests, including one that runs the desktop binary
  and fetches the dashboard from it.
- The Linux tarball was unpacked and used: a 1 MiB file downloaded and its
  sha256 matched. The native window was run under Xvfb and navigated from the
  dashboard to settings.
- Windows binaries are cross-compiled with mingw; their import tables list only
  system DLLs, but they were not executed (no Windows host in the build sandbox).

### Not ported yet

The plugin host (loading Motrix plugins from disk with a permission prompt) and
the NAS/operator admin screens answer `501 notPorted` rather than pretending.
The UI has not been pixel-compared with Motrix; `docs/parity.md` records what is
checked and what is not.

Motrix is MIT licensed; Rotrix is AGPL-3.0. See `THIRD_PARTY_NOTICES.md`.
