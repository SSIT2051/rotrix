This release was prepared by an AI agent (OpenHands) on behalf of SSIT2051.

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
