# Port map: rotrix

0 of 2 units have a Rust port.

| Stage | Done | Progress |
| --- | ---: | --- |
| Ported | 0 of 2 units | `░░░░░░░░░░░░░░░░░░░░` 0% |

**Next:** port `crates/rotrix-ui/assets/`, the unit `analyze` suggests first: `rust-anything bridge . crates/rotrix-ui/assets/`.

## Ports

None yet: `rust-anything bridge` starts one.

## Not ported yet

In the order `analyze` suggests.

| Unit | Status | Lines | Exports | Readiness |
| --- | --- | ---: | ---: | ---: |
| [`scripts/parity/`](../scripts/parity/) | blocked | 269 | 0 | 53 |
| [`crates/rotrix-ui/assets/`](../crates/rotrix-ui/assets/) | ready | 443 | 0 | 62 |

1 of these units has no port on purpose (1 blocked, 0 kept in the original), so 1 unit is left to port:

- `scripts/parity/`: blocked, Uses dynamic code (eval, code built at runtime or computed imports)

Regenerate with `rust-anything map --write`. Commit this file: when the original changes upstream, the next map marks every port whose recording it outdated.
