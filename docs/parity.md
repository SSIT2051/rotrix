# Parity: what is verified, what is not

Nothing here is a capability claim without a command that shows it.

## Verified against Motrix's own code

`scripts/parity/run.sh` runs the original TypeScript through `tsx` and diffs it
with `rotrix-parity` over generated cases:

| Surface | Motrix source | Cases |
| --- | --- | --- |
| Byte formatting | `src/shared/utils/format-bytes.ts` | 132 |
| Speed formatting | same | 132 |
| Static speed limits | same | 132 |
| Speed-limit windows | `src/core/speed-limit/effective-limits.ts` | 768 |
| Effective limits | same | 1,944 |
| Command catalogue | `src/shared/protocol/commands.ts` | 134 names |
| Query catalogue | `src/shared/protocol/queries.ts` | 77 names |
| Event catalogue | `src/shared/protocol/events.ts` | 85 names |
| Locale list | `src/shared/constants/locales.ts` | 27 codes |
| en-US keys | `src/shared/locales/en-US.json` | 2,633 keys |

## Verified over HTTP

`rust/app-cases/http/` holds a recording made with `rust-anything app record`
(12 authored requests plus 121 generated traps) and replayed against `rotrixd`
with `rust-anything app replay`: 133/133 pass; `app drift` reports no drift.

Covered: `/healthz`, `/api/version`, the six pages, `/assets/app.css`,
`/assets/app.js`, `query:getStats`, `query:getGeneralSettings`,
`query:getSpeedLimitSettings`, `query:listTasks`, an unknown channel and a
missing page.

## Verified by tests

`cargo test --workspace` — 54 tests: engine byte-exactness for single and
segmented transfers, resume after pause, HTTP error surfacing, filename parsing
(RFC 6266), settings repair, speed-limit maths, i18n fallback and RTL, SSR
pages, RPC dispatch, auth, the event socket, and task persistence across
restarts.

## Ported, but not yet diffed against the original

- RPC response bodies beyond the 11 recorded cases. Shapes follow
  `src/shared/schemas/*`, but Motrix's Fastify handlers were never run side by
  side to compare field by field.
- The UI. Palette, spacing and page list come from Motrix's CSS, but no pixel
  comparison was made against the Electron renderer.

## Not ported

| Area | Motrix units | State |
| --- | --- | --- |
| Plugin host, permissions, commands | `src/core/plugin/*` | Channels exist, answer `501 notPorted` |
| NAS / operator administration, pairing | `src/server/*` | Not ported |
| Legacy import (v1 data) flow | `src/core/legacy-import/*` | Not ported |
| Renderer crash recovery / surface probes | `src/main/renderer*` | Not ported |
| Media grabbing (yt-dlp), ffmpeg install | `src/main/media/*` | Detection queries work; installers answer `notPorted` |
| GeoIP, DNS fallback, NAT diagnostics | `src/core/geoip`, `bridge` | Not ported |
| Tray, native menus, protocol handler, AppImage integration | `src/main/*` | Not ported; `rotrix-desktop` opens a window and nothing else |
| BitTorrent / Magnet / Metalink engine | aria2 | Delegated to aria2 via `engine.backend = "aria2"`; no Rust swarm engine yet |
| Torrent creation / `.torrent` parsing | `src/core/torrent*` | Not ported |
| Electron renderer components | `src/renderer/**` | Replaced by Leptos pages, not a component-by-component port |
| Speed test providers | `src/shared/schemas/speed-limit.ts` | Settings shape only; no measurement client |

## Ported in the latest pass

These channels now do real work rather than answering `501`:

| Group | Channels | Implementation |
| --- | --- | --- |
| Directory preferences | `query:getDirectoryPreferences`, `command:mutateDirectoryPreferences`, `query:listAllowedSaveDirs` | `rotrix_core::dirs`, Motrix's limits (20 favourites, 10 recent) and error codes (`notFound`, `limitReached`, …) |
| Filesystem browsing | `query:listServerDirectories`, `query:listServerDirectoryLocations`, `query:validateServerDirectory`, `query:validateServerFile`, `command:createServerDirectory` | Real `read_dir`, `canonicalize`, `create_dir_all` |
| Opening things | `command:openExternal`, `command:revealInFolder`, `command:openTaskFile`, `command:openSettingsDirectory` | `xdg-open` / `open` / `cmd /C start` |
| Tool detection | `query:getFfmpegDetection`, `query:getYtdlpDetection`, `query:getCliToolStatus`, `query:getFfmpegInstallStatus`, `query:getYtdlpInstallStatus` | `PATH` search with the executable bit |
| Desktop state | `query:getSystemAccentColor` | `gsettings`, `defaults read`, `HKCU\...\DWM` |
| Updates | `command:checkForUpdates`, `command:downloadUpdate`, `query:getUpdateState` | GitHub releases API, version compare, asset download; installing is left to the user |
| Trackers | `command:syncTrackers`, `command:retryTrackerSources`, `query:getTrackerSyncStatus` | Fetch, parse, dedupe, cache to `trackers.json` |
| Tasks | `command:retryTasks`, `command:moveTasks`, `query:getTaskHttpRetryAvailability`, `query:getTaskActivity`, `query:getTaskInspectorActivity` | Task table plus `rotrix_core::progress` |
| Windows | `command:close/minimize/toggleMaximize/showMain/showAddTask/resizeWindow` | `WindowController` trait; the desktop shell installs a real webview controller, the server reports `{"ok": false, "target": "headless"}` |
| Onboarding | `command:acceptDisclaimer`, `command:declineDisclaimer`, `command:setDisclaimerLanguage`, `query:getDisclaimerState`, `command:setCompletionShutdown`, `query:getCompletionShutdown` | Persisted in `settings.json` |
| Engine hints | `query:getEngineTaskOptions`, `query:getTuningRecommendation` | Derived from settings and live stats |

## Verified in the latest pass

- `scripts/parity/run.sh`: 7,258 cases, all equal — 132 format ×3 functions, 768
  schedule windows, 1,944 effective-limit combinations, 3,920 media-progress
  task snapshots (`getDownloadProgress`, `getStageProgress`,
  `isMediaProcessing`, `getMediaPhaseLabel`, `getOutputSize`,
  `getProgressSortValue`, `getTransferMetrics`), 10 `finiteProgress`, 30
  `segmentFraction`, 10 `mediaProgressPercent`, 48 `shareRatio`.
- `rust-anything app replay`: 334/334 HTTP cases, including the new channel
  cases; recording has no drift. Replay runs with `ROTRIX_ACCENT_COLOR` set,
  because `query:getSystemAccentColor` answers with the machine's setting
  otherwise.
- `cargo test --workspace`: 79 tests, including a test that runs the desktop
  binary and fetches the dashboard from it.
- Release binaries: the unpacked `rotrixd` + `rotrix` downloaded a 1 MiB file
  over HTTP and the sha256 matched the source. Windows binaries are
  cross-compiled with mingw; their import table lists only system DLLs
  (`KERNEL32`, `bcrypt`, `ws2_32`, `shell32`, …) but they were not executed
  (no Windows host in the build sandbox).
- The desktop shell ran in a real WebKitGTK window under Xvfb and navigated from
  the dashboard to settings; `docs/screenshots/` holds both frames. Running it
  this way found a real bug: the engine's scheduler was started outside a Tokio
  runtime, which panicked before the server came up. Fixed, and the new
  `crates/rotrix-desktop/tests/headless.rs` keeps it fixed.

## Why `rust-anything go` and `gate` were not the gate here

`rust-anything go` profiles a runnable workload and bridges hot functions of the
original; `gate` checks one hand-translated unit through an N-API bridge.
Motrix's units import Electron (`app`, `BrowserWindow`, `ipcMain`) and start
aria2, so neither a profiled run nor a bridged unit can execute in this
environment. The tool's own guidance for a hand-written app is the recording
replayed above with `rust-anything app replay`, and the contract harness stands
in for per-unit recording by comparing Motrix's pure modules in lockstep.
