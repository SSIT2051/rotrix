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

`cargo test --workspace` — 139 tests: engine byte-exactness for single and
segmented transfers, resume after pause, HTTP error surfacing, filename parsing
(RFC 6266), settings repair, speed-limit maths, i18n fallback and RTL, SSR
pages, RPC dispatch, auth, the event socket, and task persistence across
restarts.

## Ported, but not yet diffed against the original

- The four plugin hooks Motrix's own fixtures exercise (`tests/fixtures/plugins/*`):
  the lane runs them and stages the same effects, but the fixture bundles were
  not replayed side by side against `quickjs-emscripten`.
- RPC response bodies beyond the 11 recorded cases. Shapes follow
  `src/shared/schemas/*`, but Motrix's Fastify handlers were never run side by
  side to compare field by field.
- The UI. Palette, spacing and page list come from Motrix's CSS, but no pixel
  comparison was made against the Electron renderer.

## Still not a line-by-line copy

| Area | Motrix units | State |
| --- | --- | --- |
| Plugin execution | `src/core/plugin/*` | Manifests, contributions and the permission model are parsed and stored (`rotrix_core::plugins`); `dist/plugin.js` runs in a QuickJS lane per plugin (`rotrix_core::plugin_host`) with permission-checked capabilities, hook effects and `beforeCreate` rewriting a task before it is stored (`rotrix_core::plugin_runtime`). Crypto (md5/sha1/sha256/sha384/sha512 hash, hmac, randomBytes, AES-CBC/AES-GCM), sandboxed `fs.storage`, per-plugin `config` (stored → schema default → undefined, secrets refused without a decryptor), `i18n.t` over the plugin's flattened `l10n` dictionaries and `notify` (unavailable in the server runtime) and `fs.task` live in `rotrix_core::plugin_capabilities`; outbound `http` is `rotrix_core::http` with Motrix's manifest host-pattern grammar, per-hop redirect re-validation, body cap, Range support and a JSON-backed cookie jar. `ffmpeg` is `rotrix_core::ffmpeg` (probe/run/transcode/extractAudio, path safety, codec allowlists, sanitised env, timeout and process-group kill). All of them are wired into the lane, and the hook-phase matrix (`hooks/phase-matrix.ts`) is enforced: a call the running phase forbids answers `plugin.capability.disallowed_in_phase`, and `ctx.update` is staged in the pre-hooks and refused once the task is complete |
| NAS pairing | `src/server/*` | Package settings, validation and revisioning are stored (`rotrix_core::nas`); no pairing handshake against a real NAS |
| Media grabbing | `src/main/media/*` | yt-dlp and ffmpeg are detected and installed from their release feeds; no site-specific grabber UI |
| Electron renderer components | `src/renderer/**` | Replaced by Leptos pages, not a component-by-component port |
| Speed test providers | `src/shared/schemas/speed-limit.ts` | Settings shape only; no measurement client |
| Tray icon, macOS dock behaviour | `src/main/*` | Menus, associations, protocol handler and AppImage integration are ported; the tray is not |
| Windows/macOS execution | — | Windows binaries are cross-compiled with mingw and never executed; macOS is not built |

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
| Plugins | `query:listPlugins`, `query:getPluginManifest`, `query:getPluginCommandGraph`, `command:enablePlugin`, `disablePlugin`, `installPlugin`, `updatePluginGrants`, `getPluginOperations` | Manifest parse, contribution and grant listing, enable/disable and install state persisted |
| NAS settings | `query:getNasSettings`, `command:saveNasSettings`, `command:reloadNasSettings` | Package settings validated and revisioned in `rotrix_core::nas` |
| Legacy import | `query:discoverLegacyImport`, `query:scanLegacyImport`, `command:pickLegacyImportSource`, `commitLegacyImport`, `cancelLegacyImport` | Reads a v1 data directory and maps tasks into the current store |
| Renderer supervision | `command:reportRendererFailure`, `recoverCurrentRenderer`, `acknowledgeRendererProbe`, `openRendererDiagnostics`, `query:getRendererSession` | Generation counter, exit classification, diagnostics written to disk |
| Desktop integration | `command:enableAppImageIntegration`, `removeAppImageIntegration`, `configureAppImageNativeHost`, `query:getAppImageIntegrationStatus`, `query:getApplicationMenu`, `query:getLinuxDefaultAssociations`, `query:getWindowsDefaultAssociations`, `command:installFfmpeg`, `command:installYtdlp` | Desktop entry and native-host manifests, association reports, binary download with sha256 verification |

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
- `cargo test --workspace`: 139 tests, including a test that runs the desktop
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
