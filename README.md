# Rotrix

A from-scratch Rust rewrite of [Motrix](https://github.com/agalwood/Motrix) — the
Electron download manager. Same product surface, same protocol, no Electron and
no aria2 requirement for the default path.

The original is TypeScript: 1,135 source files, ~240k lines, 1,148 test files.
This repository ports it in Rust, one surface at a time, and checks each
surface against the original's own code rather than against a description of it.

## What runs today

| Layer | Crate | Content |
| --- | --- | --- |
| Engine | `rotrix-core` | Native HTTP/HTTPS downloader: HEAD/GET probes, ranged segmented transfers, resume from `.aria2` partials, pause/resume, retry with backoff, speed caps, scheduler, task persistence (`tasks.json`), notifications |
| Download engine protocol | `rotrix-core` | Full Motrix channel catalogue (134 commands, 77 queries, 85 events) plus an aria2 JSON-RPC adapter for `engine.backend = "aria2"` |
| Settings | `rotrix-core` | Motrix's settings shape, camelCase JSON, defaults, validation and repair, `settings.json` in the data directory |
| Formatting | `rotrix-core` | `formatBytes`, `formatSpeed`, `formatSpeedLimit`, share ratio, byte-unit systems |
| Speed limits | `rotrix-core` | `computeEffectiveLimits` and `withinWindow` including the schedule, video-app and adaptive paths |
| i18n | `rotrix-core` | All 27 Motrix locales, dotted lookup with `en-US` fallback, RTL locales switch direction |
| UI | `rotrix-ui` | Leptos SSR: dashboard, downloads, trackers, plugins, notifications, settings, task dialog, Motrix palette |
| Server | `rotrix-server` | axum: pages, assets, `/rpc/*` commands and queries, `/rpc/events` websocket, bearer-token guard, health and version |
| CLI | `rotrix-cli` | `rotrix add/list/pause/resume/rm/stats/settings/notifications/format/health/status` |
| Desktop | `rotrix-desktop` | Starts the embedded server and opens it; optional native webview window (`--features webview`) |
| OS integration | `rotrix-core` | Directory preferences with Motrix's error codes, filesystem browsing, file/folder opening, binary detection, accent colour, GitHub-release updates, tracker sync, window controller |
| Parity | `rotrix-parity` | The Rust side of the Motrix-vs-Rotrix contract harness |

![Dashboard](docs/screenshots/dashboard.png)

## Download

[Releases](https://github.com/SSIT2051/rotrix/releases) carry Linux, Windows and
macOS builds from `.github/workflows/release.yml`:

| File | Contents |
| --- | --- |
| `rotrix-<version>-x86_64.AppImage` | one file, no install: run it and the app opens |
| `rotrix_<version>_amd64.deb` | Debian/Ubuntu package (menu entry, icon, `/usr/bin` tools) |
| `rotrix-<version>-1.x86_64.rpm` | Fedora/openSUSE package |
| `rotrix-<version>-linux-x86_64.tar.gz` | `rotrixd`, `rotrix`, `rotrix-desktop`, `rotrix-desktop-webview`, licence and notices |
| `rotrix-<version>-windows-x86_64.zip` | the same as `.exe`, plus `WebView2Loader.dll` for the native window |
| `rotrix-<version>-macos-arm64.tar.gz`, `rotrix-<version>-macos-x86_64.tar.gz` | the same binaries for Apple silicon and Intel |
| `rotrix-<version>-<platform>.*.sha256`, `SHA256SUMS` | checksums |

Installing on Linux:

```bash
chmod +x rotrix-0.2.1-x86_64.AppImage && ./rotrix-0.2.1-x86_64.AppImage   # no install
sudo apt install ./rotrix_0.2.1_amd64.deb                                  # Debian, Ubuntu
sudo dnf install ./rotrix-0.2.1-1.x86_64.rpm                               # Fedora, openSUSE
```

The AppImage and both packages need GTK 3 and WebKitGTK 4.1 for the native
window; without them `rotrix-desktop` still opens the UI in your browser.

`rotrix-desktop` opens the UI in your browser; `rotrix-desktop-webview` opens it
in a native window (WebKitGTK on Linux, WebView2 on Windows).

The screenshot above is the app in a native WebKitGTK window, not a mockup.

```bash
tar -xzf rotrix-0.2.1-linux-x86_64.tar.gz
cd rotrix-0.2.1-linux-x86_64
./rotrixd --host 127.0.0.1 --port 29100          # server + UI
./rotrix --url http://127.0.0.1:29100 add https://example.com/file.iso
./rotrix-desktop                                  # app shell in a browser
./rotrix-desktop-webview                          # app shell in a native window
```

Verify a download before running it:

```bash
sha256sum -c rotrix-0.2.1-linux-x86_64.tar.gz.sha256
```

The installers are built by `scripts/package/linux.sh`, which CI runs on every
change (`packaging` job) and again when a tag is pushed.

## Run it

```bash
cargo run -p rotrix-server -- --host 127.0.0.1 --port 29100   # rotrixd
cargo run -p rotrix-desktop                                    # app shell (browser)
cargo run -p rotrix-desktop --features webview                 # native window (needs libwebkit2gtk-4.1-dev)
cargo run -p rotrix-cli -- add https://example.com/ubuntu.iso --dir ~/Downloads
```

Data lives in `ROTRIX_HOME` (default: the platform data directory), holding
`settings.json`, `tasks.json` and `notifications.json`.

### Builds per platform

| Target | Command | Notes |
| --- | --- | --- |
| Linux | `cargo build --release -p rotrix-desktop` | Browser window by default; `--features webview` needs `libwebkit2gtk-4.1-dev` and `libgtk-3-dev` |
| Windows | `cargo build --release -p rotrix-desktop` | `--features webview` uses WebView2 (verified to compile for `x86_64-pc-windows-msvc`) |
| macOS | `cargo build --release -p rotrix-desktop` | `--features webview` uses WKWebView |
| Server only | `cargo build --release -p rotrix-server` | No GUI dependencies, runs headless |

## Verify it

```bash
cargo test --workspace          # 211 tests
cargo clippy --workspace --all-targets
scripts/parity/run.sh           # contract parity against a Motrix checkout
scripts/gate.sh                 # everything, plus the recorded HTTP replay
```

`scripts/parity/run.sh` imports Motrix's own TypeScript
(`format-bytes.ts`, `effective-limits.ts`, the protocol catalogues and the
locale files) through `tsx` and diffs every answer against `rotrix-parity`:

```
format:      132 cases, ok
speed:       132 cases, ok
speedLimit:  132 cases, ok
window:      768 cases, ok
limits:    1,944 cases, ok
progress:  3,920 cases, ok
share:        48 cases, ok
traySpeed:    42 cases, ok
media:       131 cases, ok  (classify, site, YouTube)
catalog.commands: 112 entries, ok  (22 plugin channels dropped on request)
catalog.queries:    65 entries, ok  (12 plugin channels dropped on request)
catalog.events:     71 entries, ok  (14 plugin channels dropped on request)
catalog.locales:    27 entries, ok
catalog.enUSKeys: 2,633 entries, ok
parity: ok
```

The HTTP contract is recorded with `rust-anything` (`rust/app-cases/`) and
replayed against `rotrixd`:

```bash
rust-anything app replay . --build "env ROTRIX_HOME=/tmp/rotrix-replay ./target/debug/rotrixd --host 127.0.0.1 --port {port}"
# 334/334 cases passed
rust-anything app drift . --build "…"   # No drift.
rust-anything gate . --build "env ROTRIX_HOME=/tmp/rotrix-gate ROTRIX_ACCENT_COLOR=#3584e4 ROTRIX_PORT={port} target/debug/rotrix-app"
# Gate passed. fmt, clippy, tests, unsafe, ported, tests and 334/334 cases.
```

`rust/` is a member of the root workspace, so the lockfile that pins the build
is `Cargo.lock` at the root; `rust-anything gate` looks for one beside the
`rust/` crate and reports "no Cargo.lock yet" for that reason alone.

GitHub Actions runs the same checks (`.github/workflows/ci.yml`), and
`.github/workflows/release.yml` builds the release archives on a tag. One
practical note: this repository stores SHA-256 object ids, and `actions/checkout`
asks for git protocol v2, which the server answers with
`mismatched algorithms: client sha1; server sha256`. Both workflows therefore run
`git clone --depth=1 --branch …` instead of the checkout action.

## Where the port stands

Motrix is 98 units by `rust-anything analyze`. Every channel in its catalogue now
answers: the probe reports 211 channels, 0 `notPorted`, 0 unknown. BitTorrent runs
on librqbit in-process, plugins/NAS/legacy-import/renderer supervision have real
implementations, and yt-dlp/ffmpeg can be installed from the app.

Plugin bundles now execute: each enabled plugin runs in its own QuickJS lane
(`rquickjs`, the same engine family as Motrix's `quickjs-emscripten`) with
permission-checked capabilities, and `beforeCreate` can rewrite a task before it
is stored.

What is still not a line-by-line copy: only the storage, metadata, commands and
log capabilities are wired behind the permission checks, NAS pairing
is stored but never handshakes with a real NAS, the UI is Leptos rather than
Vue (no pixel comparison), the tray icon is missing, Windows binaries are
cross-compiled but unexecuted, and macOS is not built. See
[docs/parity.md](docs/parity.md) for the exact list and
[docs/architecture.md](docs/architecture.md) for how the crates map onto Motrix's
processes.

## Licence

AGPL-3.0-or-later, as the repository already was. Motrix is MIT; the locale
files, palette values and channel names come from it and are credited in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
