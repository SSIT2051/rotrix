# Architecture

Motrix runs three pieces: an Electron main process (the *controller*) that owns
aria2, a Vue renderer, and a Fastify HTTP server that exposes the same protocol
to remote clients. Rotrix keeps that split but implements the controller in Rust.

| Motrix | Rotrix | Notes |
| --- | --- | --- |
| `src/main/` (Electron main, task manager, settings) | `rotrix-core` | `tasks.rs` is `task-manager.ts`, `settings.rs` is the settings schema, `native.rs` replaces aria2 for plain HTTP |
| `src/core/engine/aria2/*` | `rotrix-core/src/aria2.rs`, `native.rs` | `engine.backend = "native"` (default) or `"aria2"` |
| `src/server/http/app.ts` (Fastify) | `rotrix-server` | axum router, same `/rpc/command/*`, `/rpc/query/*`, `/rpc/events` |
| `src/renderer/` (Vue) | `rotrix-ui` | Leptos SSR, same palette, same six pages |
| `src/shared/` (protocol, locales, format, schemas) | `rotrix-core::{protocol,i18n,format,settings}` | copied values, ported logic |
| Electron shell | `rotrix-desktop` | embedded server + browser or `wry` webview |

## Request flow

```
browser / CLI / existing Motrix client
        │  POST /rpc/query/query:listTasks   (bearer token optional)
        ▼
rotrix-server  ──►  handlers.rs: channel dispatch (unknown → 404, not ported → 501)
        │
        ▼
rotrix-core TaskManager ──► native engine (segmented HTTP) or aria2 JSON-RPC
        │
        ▼
EventBus ──► /rpc/events (websocket, `event:taskUpdated`, `event:statsUpdated`, …)
```

## Why the native engine exists

aria2 is an external binary. Motrix bundles it, so a pure-Rust port cannot rely
on it for the default path. `native.rs` implements what the UI needs from aria2
for HTTP downloads: probe, split into ranges, write segments into a pre-sized
file, resume from the `.aria2` partial, retry, throttle, report speed.
BitTorrent and Metalink go through `bt_engine.rs`, which wraps librqbit: magnet,
`.torrent` and metalink adds, pause/resume/remove, per-task and session stats, UPnP
port mapping, and tracker plans applied via `AddTorrentOptions.trackers`. aria2
stays available as an alternative backend (`engine.backend = "aria2"`).
