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
| Tracker subscriptions and updates | `src/core/tracker*` | List read; subscription updates not ported |
| Media grabbing (yt-dlp), ffmpeg install | `src/main/media/*` | `command:installFfmpeg` answers `notPorted` |
| GeoIP, DNS fallback, NAT diagnostics | `src/core/geoip`, `bridge` | Not ported |
| Auto-update, tray, native menus, protocol handler | `src/main/*` | Not ported; `rotrix-desktop` opens a window and nothing else |
| BitTorrent / Magnet / Metalink engine | aria2 | Delegated to aria2 via `engine.backend = "aria2"` |
| Electron renderer components | `src/renderer/**` | Replaced by Leptos pages, not a component-by-component port |
| Speed test providers | `src/shared/schemas/speed-limit.ts` | Settings shape only; no measurement client |

## Why `rust-anything go` and `gate` were not the gate here

`rust-anything go` profiles a runnable workload and bridges hot functions of the
original; `gate` checks one hand-translated unit through an N-API bridge.
Motrix's units import Electron (`app`, `BrowserWindow`, `ipcMain`) and start
aria2, so neither a profiled run nor a bridged unit can execute in this
environment. The tool's own guidance for a hand-written app is the recording
replayed above with `rust-anything app replay`, and the contract harness stands
in for per-unit recording by comparing Motrix's pure modules in lockstep.
