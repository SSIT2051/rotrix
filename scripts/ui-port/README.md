# Renderer parity harness

The ported renderer must look like Motrix's, not merely resemble it. This
directory holds the tools that make that measurable, plus the reference
snapshots they measure against.

## What is compared

| Layer | Tool | Pass condition |
| --- | --- | --- |
| Markup | `domdiff.py` | zero differences |
| Pixels | `compare.py` | mean channel difference below 0.05 and under 100 pixels differing by more than 8 |
| Behaviour | `scripts/parity/run.sh` | the RPC contract parity suite |

`check.sh` runs both layers for every ported route against the committed
captures, so the port can be verified without the original running:

```sh
cargo build -p rotrix-server && ./target/debug/rotrixd --port 29100 &
PLAYWRIGHT_HOME=/tmp/motrix scripts/ui-port/check.sh          # all routes
PLAYWRIGHT_HOME=/tmp/motrix scripts/ui-port/check.sh settings # one route
```

Routes whose pixels depend on live state (the dashboard prints counters and the
current speed) are compared for structure only; their reference screenshot is
kept for eyeballing.

`domdiff.py` walks both documents in order and compares, node by node: tag,
`data-slot`, `class`, and every `data-*` / `role` attribute. Those attributes
decide Tailwind variants, so a missing `data-orientation` breaks styling even
when the class list matches. Hidden subtrees, `<script>`, `<style>` and the
inside of `<svg>` are skipped: the original inlines icon paths through React
while the port writes them as inner HTML.

## Fixtures

`fixtures/*.html` are `#root` snapshots of the running original, captured with
the harness below, and `reference/*.png` are the matching screenshots. They are
the authority for markup and pixels; regenerate them only when the upstream
renderer changes.

`assets.py` vendors the renderer's artwork (webp tiles, fonts, logo, the built
`app.css`) into `crates/rotrix-ui/assets/motrix`, where `assets.rs` embeds it.

## Capture

```sh
# 1. Build and run Motrix's own renderer (reference) and rotrixd (candidate).
cd /tmp/motrix && npm run build:renderer-web      # serves dist on :29300
cd /workspace/project/rotrix && cargo run --release -p rotrix-server -- --port 29100

# 2. Snapshot markup and pixels of a route.
export PLAYWRIGHT_HOME=/tmp/motrix        # any directory with playwright installed
node scripts/ui-port/capture.mjs --base http://127.0.0.1:29300 --route / --out /tmp/ui/ref --api http://127.0.0.1:29100
node scripts/ui-port/capture.mjs --base http://127.0.0.1:29100 --route /next --out /tmp/ui/port
```

The reference renderer talks to the API through the harness's request proxy, so
both sides read the same tasks and settings. Animations are always frozen:
without that the status dot's pulse ring lands on a different frame and shows
up as a spurious difference.

## Compare

```sh
python3 scripts/ui-port/domdiff.py scripts/ui-port/fixtures/root.html /tmp/ui/port/root.html
python3 scripts/ui-port/compare.py /tmp/ui/ref/root.png /tmp/ui/port/root.png
```

`tree.py` prints the `#root` subtree of a capture, which is how a mismatch is
located before reading the diff:

```sh
python3 scripts/ui-port/tree.py scripts/ui-port/fixtures/settings.html
```

`blueprint.py` prints the same tree with the constant `extract.py` generated for
each node, which is the map a route is written against:

```sh
python3 scripts/ui-port/blueprint.py downloads
```

Class names are numbered by collision order, so a node's constant can only be
resolved by replaying that pass; the blueprint does it and saves the damage of
picking a look-alike constant by hand.

`seed.py` writes the task table the captures were taken with. The downloads
route renders rows only when the server has tasks, and rotrixd saves its
in-memory table on exit, so seed while it is stopped:

```sh
pkill -f 'rotrixd --host 127.0.0.1 --port 29100'
python3 scripts/ui-port/seed.py /tmp/ui/rh          # ROTRIX_HOME of that server
ROTRIX_HOME=/tmp/ui/rh ./target/debug/rotrixd --host 127.0.0.1 --port 29100 &
```

Generated ids (`data-id` on the scroll area, `data-task-id` on a row) are
ignored by `domdiff.py`: they identify a node, they do not style it.

`extract.py` regenerates `crates/rotrix-ui/src/motrix/{classes,icons}.rs` from the
fixtures, so hand-copied class strings never enter the port:

```sh
python3 scripts/ui-port/extract.py scripts/ui-port/fixtures/*.html
```
