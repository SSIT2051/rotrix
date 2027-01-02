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
| Download source admission | `src/shared/lib/download-source.ts`, `src/core/task/source-admission.ts` | 102 URLs, 12 mirror lists |
| Magnet identity rules | `@motrix/torrent/magnet` (via `analyzeDownloadSource`) | included in the 102 URLs |
| HLS master playlists | `src/core/media/hls-parser.ts` | 20 fixtures |
| HLS media playlists | same | 20 fixtures |
| DASH manifests | `src/core/media/dash-parser.ts` | 15 fixtures |

## Verified over HTTP

`rust/app-cases/http/` holds a recording made with `rust-anything app record`
and replayed against `rotrixd` with `rust-anything app replay`: 334/334 pass;
`app drift` reports no drift. `rust-anything gate` then repeats the replay
against `target/debug/rotrix-app` and adds fmt, clippy, `cargo test`, the
`unsafe` scan, the `unimplemented!`/`todo!` scan and the test baseline.

Covered: `/healthz`, `/api/version`, the six pages, `/assets/app.css`,
`/assets/app.js`, `query:getStats`, `query:getGeneralSettings`,
`query:getSpeedLimitSettings`, `query:listTasks`, an unknown channel and a
missing page.

## Verified against the original renderer

`scripts/ui-port/check.sh` renders a route from `rotrixd` in Chromium and diffs
the markup with the capture taken from Motrix's own renderer
(`scripts/ui-port/fixtures/`), node by node: tag, `data-slot`, the full class
list, and the `data-*`/`state`/`title` attributes that drive Tailwind variants
and the accessibility tree.

```
root           158 nodes, 0 differences
settings        73 nodes, 0 differences, pixels 0.0000 mean, 0 pixels > 8
downloads      254 nodes, 0 differences
notifications   82 nodes, 0 differences
```

Two differences are out of scope and named in the script rather than hidden by
a loose comparison: the dashboard, downloads and notifications captures were
taken against a live engine, so their counters, speeds and clock-derived labels
move between runs (compared by shape, and their pixels skipped); and the
notifications capture was taken while four notifications were unread but
already marked read, so its "Mark all read" button is enabled where a faithful
render of those rows disables it. The remaining markup, including that button's
`aria-disabled`, label and class, is compared.

## Verified by tests

`cargo test --workspace` — 211 tests: engine byte-exactness for single and
segmented transfers, resume after pause, HTTP error surfacing, filename parsing
(RFC 6266), settings repair, speed-limit maths, i18n fallback and RTL, SSR
pages, RPC dispatch, auth, the event socket, and task persistence across
restarts.

## Download source admission

`rotrix_core::download_source` ports `analyzeDownloadSource` (`src/shared/lib/download-source.ts`)
and `admitDownloadSources` / `admitHttpSource` (`src/core/task/source-admission.ts`).
The representation rules are diffed case by case against the TypeScript: 102 URLs
(including IDN hosts, IPv6 literals, legacy IPv4 spellings, percent and dot-segment
rewrites, backslashes, unescaped specials, credentials, oversized encoded Unicode and
27 magnet shapes) plus 12 mirror lists that exercise `tooManySources`, `mixedProtocols`
and per-index failures. `patches` in `scripts/parity/motrix-side.mts` load
`src/shared/lib/download-source.ts` directly, and it now resolves: Motrix declares
`@motrix/torrent` in `package.json`, so the harness installs that package instead of
relying on `node_modules` from a full `npm install`.

`TaskManager::add_task` admits the whole list before any engine or save-directory work
and downloads the admitted `requestUrl`; a resolved media stream is admitted again with
stage `resolution`, the way Motrix does. Refusals name Motrix's error key,
`task.add.sourceErrors.<reason>`.

## Deliberately not ported

Third-party plugin support was dropped on request: no QuickJS sandbox, no
manifest/grant model, no registry and no plugin RPC channels. The catalogue
diff in `scripts/parity/compare.py` names the 22 commands, 12 queries and 14
events that Motrix has and Rotrix no longer answers, so a missing *other*
channel still fails parity.

## Ported, but not yet diffed against the original

- RPC response bodies beyond the 11 recorded cases. Shapes follow
  `src/shared/schemas/*`, but Motrix's Fastify handlers were never run side by
  side to compare field by field.
- Routes beyond the four above: the task-add dialog, the palette overlay and
  the trackers and plugins pages have no capture yet.

## Still not a line-by-line copy

| Area | Motrix units | State |
| --- | --- | --- |
| Plugins | `src/core/plugin/*`, `src/renderer/routes/plugins/*` | Removed on request. Motrix's plugin sandbox (QuickJS lane, manifests, grants, registry, 22 commands + 12 queries + 14 events) is not ported: `scripts/parity/compare.py` lists those channels as deliberately dropped, so any *other* missing channel still fails the run |
| NAS pairing | `src/server/*` | Package settings, validation and revisioning are stored (`rotrix_core::nas`); no pairing handshake against a real NAS |
| Media grabbing | `src/main/media/*`, `src/shared/lib/media-url.ts`, `src/core/media/ytdlp/*` | `rotrix_core::media_url` ports `classifyMediaUrl` (video page / direct file / unknown), `extractExtension`, `isVideoFilePath`, `isMediaSiteUrl` and `isYouTubeUrl`; `rotrix_core::media` ports the locator (configured path → `ROTRIX_YT_DLP_PATH` → `PATH`), the `--dump-single-json` inspection, format selection with the height cap, filename sanitising and the manual proxy URL. `add_task` resolves a video page into its stream when `media.ytdlpEnabled` is set, and the settings page exposes the media section. `rotrix_core::media_plan`, `rotrix_core::hls` and `rotrix_core::dash` port the segment plan and both manifest readers, and the built-in engine downloads an HLS manifest itself: master → variant, init segment, every media part in order, byte ranges honoured. Not ported: the format-picker overlay (`selectBeforeDownload` is stored but does not prompt), ffmpeg muxing, AES-128 segment decryption (the engine refuses those playlists and leaves them to yt-dlp) and DASH downloading (the plan is produced, only HLS is fetched) |
| Electron renderer components | `src/renderer/**` | Replaced by Leptos pages, not a component-by-component port |
| Speed test providers | `src/shared/schemas/speed-limit.ts` | Settings shape only; no measurement client |
| Tray | `src/main/platform/{tray,tray-icon,tray-speedometer,desktop-background-policy}.ts`, `src/main/menu/contributions/tray.ts` | `rotrix_core::tray` ports the background policy (tray kept, window released), `formatSpeed` and `buildSpeedometerSvg`, and `rotrix-tray` renders Motrix's own artwork with `resvg`, keeps the nine-item menu in registry order and, behind `--features tray`, drives a real `tray-icon` item: engine-active artwork, macOS speedometer, settings-driven colour and run mode. Parity diffs 42 speed labels, 18 policy combinations and 5 speedometer SVGs against Motrix's TypeScript |
| Windows/macOS execution | — | The Windows job builds with mingw, boots `rotrixd.exe` on `windows-latest` and drives `/healthz`, `query:listTasks`, `query:getSettings` and the dashboard; the macOS job builds the tray and the webview shell on `macos-latest` and drives the same RPC surface. Neither runs the GUI, so window behaviour is only exercised on Linux |

Everything else in Motrix's channel catalogue answers with real work: the probe
reports **211 channels, 0 notPorted, 0 unknown, 133 ok, 78 invalid** (a 400 for
empty arguments is the expected answer for a mutating channel).

## Ported channels

Every channel below does real work rather than answering `501`:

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
| BitTorrent | `command:addTorrentTask`, `changeBtStorage`, `cancelBtStorage`, `downloadAllTorrents`, `handleDroppedTorrent`, `nextTorrent`, `pickTorrentSource`, `saveTorrentFile`, `requestDefaultTorrentHandler` | `rotrix_core::bt_engine` on librqbit: magnet, `.torrent` and metalink adds, pause/resume/remove, per-task and session stats surfaced through the task tables |
| Tracker plans | `command:setTaskBtTracker`, `command:syncTaskBtTracker`, `query:getTaskBtTracker` | Plans stored per task in `tracker-plans.json`, applied through `AddTorrentOptions.trackers` |
| NAT / UPnP | `command:enableNat`, `disableNat`, `forceRemapNat`, `exportNatBundle`, `getNatDiagnostic`, `runNatDiagnostic`, `query:getNatStatus`, `query:getNatDiagnostic` | `librqbit-upnp` gateway discovery and port mapping, with a JSON diagnostic bundle |
| Torrent authoring | `command:createTorrent`, `command:parseTorrent` | Bencode writer/reader, info hash cross-checked against librqbit |
| NAS settings | `query:getNasSettings`, `command:saveNasSettings`, `command:reloadNasSettings` | Package settings validated and revisioned in `rotrix_core::nas` |
| Legacy import | `query:discoverLegacyImport`, `query:scanLegacyImport`, `command:pickLegacyImportSource`, `commitLegacyImport`, `cancelLegacyImport` | Reads a v1 data directory and maps tasks into the current store |
| Renderer supervision | `command:reportRendererFailure`, `recoverCurrentRenderer`, `acknowledgeRendererProbe`, `openRendererDiagnostics`, `query:getRendererSession` | Generation counter, exit classification, diagnostics written to disk |
| Desktop integration | `command:enableAppImageIntegration`, `removeAppImageIntegration`, `configureAppImageNativeHost`, `query:getAppImageIntegrationStatus`, `query:getApplicationMenu`, `query:getLinuxDefaultAssociations`, `query:getWindowsDefaultAssociations`, `command:installFfmpeg`, `command:installYtdlp` | Desktop entry and native-host manifests, association reports, binary download with sha256 verification |

## Verified in the latest pass

- `scripts/parity/run.sh`: 7,753 cases, all equal — 132 format ×3 functions, 768
  schedule windows, 1,944 effective-limit combinations, 3,920 media-progress
  task snapshots (`getDownloadProgress`, `getStageProgress`,
  `isMediaProcessing`, `getMediaPhaseLabel`, `getOutputSize`,
  `getProgressSortValue`, `getTransferMetrics`), 10 `finiteProgress`, 30
  `segmentFraction`, 10 `mediaProgressPercent`, 48 `shareRatio`, 42 tray speed
  labels, 18 tray policies, 5 speedometer SVGs, and 131 URLs ×3 media-URL
  answers (`classifyMediaUrl`, `isMediaSiteUrl`, `isYouTubeUrl`).
- `scripts/ui-port/check.sh`: 4 rendered routes, 0 markup differences, and the
  settings screenshot matching to a 0.0000 mean difference.
- `rust-anything app replay`: 334/334 HTTP cases, including the new channel
  cases; recording has no drift. Replay runs with `ROTRIX_ACCENT_COLOR` set,
  because `query:getSystemAccentColor` answers with the machine's setting
  otherwise.
- `cargo test --workspace`: 211 tests, including a test that runs the desktop
  binary and fetches the dashboard from it, torrent creation checked against
  librqbit's info hash, and a librqbit session that adds a torrent with a
  tracker plan attached.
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
