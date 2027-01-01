# Renderer parity harness

The ported renderer must look like Motrix's, not merely resemble it. This
directory holds the tools that make that measurable, plus the reference
snapshots they measure against.

## What is compared

| Layer | Tool | Pass condition |
| --- | --- | --- |
| Markup | `domdiff.py` | zero differences |
| Pixels | `compare.sh` | mean channel difference below 0.05 and under 100 pixels differing by more than 8 |
| Behaviour | `scripts/parity/run.sh` | the RPC contract parity suite |

`domdiff.py` walks both documents in order and compares, node by node: tag,
`data-slot`, `class`, and every `data-*` / `role` attribute. Those attributes
decide Tailwind variants, so a missing `data-orientation` breaks styling even
when the class list matches. Hidden subtrees, `<script>`, `<style>` and the
inside of `<svg>` are skipped: the original inlines icon paths through React
while the port writes them as inner HTML.

## Fixtures

`fixtures/*.html` are `#root` snapshots of the running original, captured with
the harness below. They are the authority for markup; regenerate them only when
the upstream renderer changes.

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

`extract.py` regenerates `crates/rotrix-ui/src/motrix/{classes,icons}.rs` from the
fixtures, so hand-copied class strings never enter the port:

```sh
python3 scripts/ui-port/extract.py scripts/ui-port/fixtures/*.html
```
