# Rust migration plan: motrix (TypeScript/JavaScript)

2 packages, 1135 source files (240547 lines), 1148 test files, 305 UI files, grouped into 98 units.

| Ready | Caution | Blocked | Keep in source language |
| ---: | ---: | ---: | ---: |
| 23 | 57 | 2 | 16 |

## Start here

Check runtime dependencies and side effects before porting. Priority combines readiness, loops, tests and size. Test counts show direct runtime imports.

| # | Unit | Status | Next step | Lines | Priority | Readiness | Tests | Bridge | Main risks |
| ---: | --- | --- | --- | ---: | ---: | ---: | ---: | --- | --- |
| 1 | `src/shared/task-error/` | ready | record | 102 | 74 | 94 | 2 | napi-rs | Insertion-ordered maps and object keys (3); Exceptions (1); JSON round-trips (1) |
| 2 | `src/core/plugin/permissions/` | ready | record | 258 | 60 | 69 | 4 | napi-rs | String offsets and slicing (11); Regex features the `regex` crate lacks (2); Regexes built at runtime (1) |
| 3 | `packaging/fnos/app/` | ready | review | 233 | 64 | 70 | 1 | napi-rs | String offsets and slicing (2); Regex features the `regex` crate lacks (1); Async and promises (41) |
| 4 | `src/core/lib/` | ready | review | 154 | 62 | 69 | 2 | napi-rs | Regex features the `regex` crate lacks (1); Async and promises (7); Callback-shaped APIs (2) |
| 5 | `src/core/process/` | ready | review | 247 | 56 | 77 | 0 | napi-rs | Regex features the `regex` crate lacks (1); State outside the arguments (globals, environment) (3); Async and promises (2) |
| 6 | `packages/safari-bootstrap/` | ready | review | 240 | 55 | 73 | 0 | napi-rs | String offsets and slicing (1); Async and promises (11); State outside the arguments (globals, environment) (5) |
| 7 | `src/core/probe/` | ready | review | 369 | 55 | 60 | 5 | napi-rs | Regex features the `regex` crate lacks (4); String offsets and slicing (1); Regexes built at runtime (1) |
| 8 | `packaging/synology/app/` | ready | review | 411 | 53 | 50 | 1 | napi-rs | String offsets and slicing (4); Regex features the `regex` crate lacks (3); Async and promises (73) |
| 9 | `src/shared/` | caution | review | 10727 | 21 | 0 | 491 | napi-rs | String offsets and slicing (66); Regex features the `regex` crate lacks (50); Intl and locale-aware strings (7) |
| 10 | `src/main/commands/` | ready | review | 202 | 68 | 82 | 7 | napi-rs | Callback-shaped APIs (6); Insertion-ordered maps and object keys (3); Async and promises (2) |

### `src/shared/task-error/`

102 lines in 2 files, full import wave 0, priority 74, readiness 94, bridge **napi-rs**.

- parseDetailParams: `raw` is decoded inside (JSON.parse(raw), src/shared/task-error/detail-params.ts:13): generated strings may miss cases that depend on the decoded content. Record real payloads with `--inputs`.
- The cycle with src/shared/ includes type-only imports. Share the types and follow runtime dependencies for port order.
- Share types from `src/shared/` without loading those units at runtime.
- 2 test files import it directly.
- Insertion-ordered maps and object keys x3: `src/shared/task-error/descriptor.ts:15`, `src/shared/task-error/descriptor.ts:16`, `src/shared/task-error/detail-params.ts:21`
- Exceptions x1: `src/shared/task-error/detail-params.ts:12`
- JSON round-trips x1: `src/shared/task-error/detail-params.ts:13`

### `src/core/plugin/permissions/`

258 lines in 2 files, full import wave 0, priority 60, readiness 69, bridge **napi-rs**.

- Leaf: imports no other unit.
- 4 test files import it directly.
- String offsets and slicing x11: `src/core/plugin/permissions/host-pattern.ts:44`, `src/core/plugin/permissions/host-pattern.ts:46`, `src/core/plugin/permissions/host-pattern.ts:55`
- Regex features the `regex` crate lacks x2: `src/core/plugin/permissions/host-pattern.ts:64`, `src/core/plugin/permissions/host-pattern.ts:122`
- Regexes built at runtime x1: `src/core/plugin/permissions/host-pattern.ts:77`
- Insertion-ordered maps and object keys x2: `src/core/plugin/permissions/host-pattern.ts:1`, `src/core/plugin/permissions/host-pattern.ts:16`
- URL and encoding APIs x2: `src/core/plugin/permissions/host-pattern.ts:93`, `src/core/plugin/permissions/host-pattern.ts:172`
- Exceptions x2: `src/core/plugin/permissions/host-pattern.ts:92`, `src/core/plugin/permissions/host-pattern.ts:171`

### `packaging/fnos/app/`

233 lines in 1 file, full import wave 0, priority 64, readiness 70, bridge **napi-rs**.

- Leaf: imports no other unit.
- 1 test file imports it directly.
- String offsets and slicing x2: `packaging/fnos/app/lifecycle.mjs:67`, `packaging/fnos/app/lifecycle.mjs:68`
- Regex features the `regex` crate lacks x1: `packaging/fnos/app/lifecycle.mjs:70`
- Async and promises x41: `packaging/fnos/app/lifecycle.mjs:89`, `packaging/fnos/app/lifecycle.mjs:92`, `packaging/fnos/app/lifecycle.mjs:101`
- State outside the arguments (globals, environment) x7: `packaging/fnos/app/lifecycle.mjs:125`, `packaging/fnos/app/lifecycle.mjs:209`, `packaging/fnos/app/lifecycle.mjs:231`
- Exceptions x18: `packaging/fnos/app/lifecycle.mjs:23`, `packaging/fnos/app/lifecycle.mjs:27`, `packaging/fnos/app/lifecycle.mjs:34`
- Clock and random numbers x4: `packaging/fnos/app/lifecycle.mjs:154`, `packaging/fnos/app/lifecycle.mjs:156`, `packaging/fnos/app/lifecycle.mjs:216`
- JSON round-trips x2: `packaging/fnos/app/lifecycle.mjs:136`, `packaging/fnos/app/lifecycle.mjs:211`

### `src/core/lib/`

154 lines in 3 files, full import wave 0, priority 62, readiness 69, bridge **napi-rs**.

- Leaf: imports no other unit.
- 2 test files import it directly.
- Regex features the `regex` crate lacks x1: `src/core/lib/github-release-download.ts:73`
- Async and promises x7: `src/core/lib/github-release-download.ts:19`, `src/core/lib/github-release-download.ts:39`, `src/core/lib/github-release-download.ts:49`
- Callback-shaped APIs x2: `src/core/lib/github-release-download.ts:24`, `src/core/lib/ids.ts:16`
- URL and encoding APIs x2: `src/core/lib/github-release-download.ts:27`, `src/core/lib/github-release-download.ts:51`
- Insertion-ordered maps and object keys x1: `src/core/lib/github-release-download.ts:1`
- Class inheritance x1: `src/core/lib/github-release-download.ts:9`
- Exceptions x18: `src/core/lib/github-release-download.ts:35`, `src/core/lib/github-release-download.ts:38`, `src/core/lib/github-release-download.ts:45`
- Clock and random numbers x2: `src/core/lib/github-release-download.ts:84`, `src/core/lib/github-release-download.ts:85`

### `src/core/process/`

247 lines in 1 file, full import wave 0, priority 56, readiness 77, bridge **napi-rs**.

- Leaf: imports no other unit.
- Regex features the `regex` crate lacks x1: `src/core/process/command-runner.ts:76`
- State outside the arguments (globals, environment) x3: `src/core/process/command-runner.ts:71`, `src/core/process/command-runner.ts:115`, `src/core/process/command-runner.ts:118`
- Async and promises x2: `src/core/process/command-runner.ts:122`, `src/core/process/command-runner.ts:125`
- Dynamic typing x1: `src/core/process/command-runner.ts:201`
- Callback-shaped APIs x1: `src/core/process/command-runner.ts:21`
- Exceptions x7: `src/core/process/command-runner.ts:131`, `src/core/process/command-runner.ts:203`, `src/core/process/command-runner.ts:216`

## Why these picks, and what is left to decide

- `src/shared/task-error/`: Pick 1 of 10: priority 74, readiness 94, 102 lines, status ready. Runtime wave 0. Record representative inputs and expected outputs before porting.
  - 2 of 3 exports cannot cross the bridge as declared: `bridge` keeps them in the original and says why.
- `src/core/plugin/permissions/`: Pick 2 of 10: priority 60, readiness 69, 258 lines, status ready. Runtime wave 0. Record representative inputs and expected outputs before porting.
  - Look at `src/core/plugin/permissions/host-pattern.ts:44`, `src/core/plugin/permissions/host-pattern.ts:46`, `src/core/plugin/permissions/host-pattern.ts:55`, `src/core/plugin/permissions/host-pattern.ts:64`, `src/core/plugin/permissions/host-pattern.ts:122`.
- `packaging/fnos/app/`: Pick 3 of 10: priority 64, readiness 70, 233 lines, status ready. Runtime wave 0. Review the flagged boundaries before recording.
  - Within 2 priority points of `src/core/lib/`: the scores do not tell them apart. Ask which the user needs first.
  - Check for shared state on this path. Compare repeated calls and a fresh run.
  - Check for time or randomness on this path. Pin those inputs before recording.
  - 1 of 5 exports cannot cross the bridge as declared: `bridge` keeps it in the original and says why.
  - Look at `packaging/fnos/app/lifecycle.mjs:125`, `packaging/fnos/app/lifecycle.mjs:154`, `packaging/fnos/app/lifecycle.mjs:67`, `packaging/fnos/app/lifecycle.mjs:68`, `packaging/fnos/app/lifecycle.mjs:70`.
- `src/core/lib/`: Pick 4 of 10: priority 62, readiness 69, 154 lines, status ready. Runtime wave 0. Review the flagged boundaries before recording.
  - Check for time or randomness on this path. Pin those inputs before recording.
  - 5 of 8 exports cannot cross the bridge as declared: `bridge` keeps them in the original and says why.
  - Look at `src/core/lib/github-release-download.ts:84`, `src/core/lib/github-release-download.ts:73`.
- `src/core/process/`: Pick 5 of 10: priority 56, readiness 77, 247 lines, status ready. Runtime wave 0. Review the flagged boundaries before recording.
  - Within 1 priority points of `packages/safari-bootstrap/`: the scores do not tell them apart. Ask which the user needs first.
  - Check for shared state on this path. Compare repeated calls and a fresh run.
  - 2 of 5 exports cannot cross the bridge as declared: `bridge` keeps them in the original and says why.
  - Look at `src/core/process/command-runner.ts:71`, `src/core/process/command-runner.ts:76`.
- `packages/safari-bootstrap/`: Pick 6 of 10: priority 55, readiness 73, 240 lines, status ready. Runtime wave 0. Review the flagged boundaries before recording.
  - Ties with `src/core/probe/` on priority; it comes first by its higher readiness. If the user needs `src/core/probe/` sooner, take that one first.
  - Check for shared state on this path. Compare repeated calls and a fresh run.
  - Capture and compare stdout. Check constructor output separately from class replay.
  - Look at `packages/safari-bootstrap/build.mjs:9`, `packages/safari-bootstrap/test-integration.mjs:37`.
- `src/core/probe/`: Pick 7 of 10: priority 55, readiness 60, 369 lines, status ready. Runtime wave 0. Review the flagged boundaries before recording.
  - Within 2 priority points of `packaging/synology/app/`: the scores do not tell them apart. Ask which the user needs first.
  - Check for shared state on this path. Compare repeated calls and a fresh run.
  - Check for time or randomness on this path. Pin those inputs before recording.
  - 6 of 8 exports cannot cross the bridge as declared: `bridge` keeps them in the original and says why.
  - Look at `src/core/probe/disk-probe.ts:19`, `src/core/probe/disk-probe.ts:75`, `src/core/probe/disk-probe-darwin.ts:15`, `src/core/probe/disk-probe-linux.ts:36`, `src/core/probe/disk-probe-linux.ts:67`.
- `packaging/synology/app/`: Pick 8 of 10: priority 53, readiness 50, 411 lines, status ready. Runtime wave 0. Review the flagged boundaries before recording.
  - Check for shared state on this path. Compare repeated calls and a fresh run.
  - Check for time or randomness on this path. Pin those inputs before recording.
  - 2 of 7 exports cannot cross the bridge as declared: `bridge` keeps them in the original and says why.
  - Look at `packaging/synology/app/lifecycle.mjs:31`, `packaging/synology/app/lifecycle.mjs:314`, `packaging/synology/app/lifecycle.mjs:164`, `packaging/synology/app/lifecycle.mjs:185`, `packaging/synology/app/lifecycle.mjs:227`.
- `src/shared/`: Pick 9 of 10: priority 21, readiness 0, 10727 lines, status caution. Runtime wave 0. The import cycle includes `src/shared/constants/`, `src/shared/lib/`, `src/shared/protocol/`, `src/shared/schemas/` and 1 more. Review the flagged boundaries before recording.
  - Trace one entry through the cycle and test that boundary before splitting it.
  - Imports it could not follow (aliases or virtual modules), so its dependencies may be incomplete: `@shared/locales/en-US.json` in `src/shared/i18n-resources.ts`, `@shared/locales/zh-CN.json` in `src/shared/i18n-resources.ts`, `@shared/locales/ar.json` in `src/shared/i18n-resources.ts`.
  - No Rust crate is known for `@motrix/nat`, `@motrix/plugin-manifest-schema`, `@motrix/torrent`, `@noble/hashes`: find one, or port them first.
  - 74 of 130 exports cannot cross the bridge as declared: `bridge` keeps them in the original and says why.
  - Look at `src/shared/i18n-resources.ts`, `src/shared/app-update-channel.ts:11`, `src/shared/lib/app-deep-link.ts:23`, `src/shared/lib/app-deep-link.ts:40`, `src/shared/app-update-channel.ts:4`.
- `src/main/commands/`: Pick 10 of 10: priority 68, readiness 82, 202 lines, status ready. Runtime wave 1. Check `src/shared/` first. Review the flagged boundaries before recording.
  - Runtime dependency `src/shared/`. Resolve the missing imports and check the dependency order again.
  - Runtime dependency `src/shared/`. Verify the external package boundary before choosing a Rust replacement.
  - Runtime dependency `src/shared/`. Trace one entry through the cycle and test that boundary before splitting it.
  - Check for shared state on this path. Compare repeated calls and a fresh run.
  - 8 of 10 exports cannot cross the bridge as declared: `bridge` keeps them in the original and says why.
  - Look at `src/shared/i18n-resources.ts`, `src/main/commands/menu-context.ts:5`.
- `packages/native-host/build.mjs`: Defer this unit until the checks below are resolved. Runtime wave 9. Check `packages/native-host/package-flatpak-companion.mjs` first.
  - Runtime dependency `packages/native-host/package-flatpak-companion.mjs`. `main` is defined twice. Rename one export. If they are in separate files, you can bridge a file alone.
  - Runtime dependency `packages/native-host/package-flatpak-companion.mjs`. Resolve the blocker or isolate this dependency behind a data-only interface.
  - Runtime dependency `packages/native-host/package-flatpak-companion.mjs`. Resolve the missing imports and check the dependency order again.
  - Runtime dependency `packages/native-host/package-flatpak-companion.mjs`. Verify the external package boundary before choosing a Rust replacement.
  - Runtime dependency `packages/native-host/package-flatpak-companion.mjs`. Trace one entry through the cycle and test that boundary before splitting it.
  - Check for shared state on this path. Compare repeated calls and a fresh run.
  - Runtime dependency `packages/native-host/package-flatpak-companion.mjs`. Check for time or randomness on this path. Pin those inputs before recording.
  - Runtime dependency `packages/native-host/package-flatpak-companion.mjs`. Compare arguments after each call as well as the return value.
  - 2 of 4 exports cannot cross the bridge as declared: `bridge` keeps them in the original and says why.
  - Look at `scripts/obsidian-docs.mjs:141`, `scripts/postinstall.mjs:72`, `scripts/build-fnos-package.mjs`, `packages/native-host/build.mjs:84`, `scripts/check-plugin-security.mjs:32`.
- `src/main/legacy-import/`: Defer this unit until the checks below are resolved. Runtime wave 10. Check `src/core/bridge-receiver/`, `src/main/bridge/`, `src/main/lib/`, `src/shared/` first.
  - Runtime dependency `src/main/bridge/`. Resolve the blocker or isolate this dependency behind a data-only interface.
  - Runtime dependency `src/core/bridge-receiver/`. Resolve the missing imports and check the dependency order again.
  - Runtime dependency `src/core/bridge-receiver/`. Trace one entry through the cycle and test that boundary before splitting it.
  - Check for shared state on this path. Compare repeated calls and a fresh run.
  - Runtime dependency `src/core/bridge-receiver/`. Check for time or randomness on this path. Pin those inputs before recording.
  - No Rust crate is known for `electron`, `write-file-atomic`: find one, or port them first.
  - 3 of 4 exports cannot cross the bridge as declared: `bridge` keeps them in the original and says why.
  - Look at `src/core/bridge/extension-identity-resolver.ts`, `src/main/legacy-import/desktop-import.ts:37`, `src/core/bridge-receiver/progress-mapping.ts:70`, `src/main/legacy-import/desktop-import.ts:255`.

## Order by package

The full import wave includes type-only dependencies. Use the runtime plan under Start here for port order.

### 1. motrix-turbo (`.`, node, 1146 test files)

| Full import wave | Unit | Status | Lines | Readiness | Bridge | Main risks |
| ---: | --- | --- | ---: | ---: | --- | --- |
| 0 | `src/shared/platform/` | ready | 14 | 100 | napi-rs | - |
| 0 | `src/core/plugin/circuit/` | caution | 85 | 99 | napi-rs | Callback-shaped APIs (2); Insertion-ordered maps and object keys (1) |
| 0 | `src/renderer/components/desktop-kit/marquee-selection/` | keep | 342 | 96 | keep | Callback-shaped APIs (2); Number semantics (2) |
| 0 | `src/main/quit/` | caution | 114 | 95 | napi-rs | Callback-shaped APIs (17); Async and promises (1) |
| 0 | `src/shared/task-error/` | ready | 102 | 94 | napi-rs | Insertion-ordered maps and object keys (3); Exceptions (1) |
| 0 | `packages/finalize-fs/` | ready | 65 | 82 | napi-rs | String offsets and slicing (2); State outside the arguments (globals, environment) (5) |
| 0 | `src/renderer/components/desktop-kit/selection/` | caution | 312 | 79 | napi-rs | Insertion-ordered maps and object keys (22); Callback-shaped APIs (17) |
| 0 | `src/core/process/` | ready | 247 | 77 | napi-rs | Regex features the `regex` crate lacks (1); State outside the arguments (globals, environment) (3) |
| 0 | `packages/safari-bootstrap/` | ready | 240 | 73 | napi-rs | String offsets and slicing (1); Async and promises (11) |
| 0 | `packaging/fnos/app/` | ready | 233 | 70 | napi-rs | String offsets and slicing (2); Regex features the `regex` crate lacks (1) |
| 0 | `src/core/lib/` | ready | 154 | 69 | napi-rs | Regex features the `regex` crate lacks (1); Async and promises (7) |
| 0 | `src/core/plugin/permissions/` | ready | 258 | 69 | napi-rs | String offsets and slicing (11); Regex features the `regex` crate lacks (2) |
| 0 | `packaging/synology/app/` | ready | 411 | 50 | napi-rs | String offsets and slicing (4); Regex features the `regex` crate lacks (3) |
| 0 | `packaging/fnos/cmd/` | caution | 715 | 35 | napi-rs | Regex features the `regex` crate lacks (5); String offsets and slicing (2) |
| 0 | `src/core/session/migrations/` | caution | 1809 | 26 | napi-rs | String offsets and slicing (15); Regex features the `regex` crate lacks (2) |
| 0 | `src/shared/` | caution | 10727 | 0 | napi-rs | String offsets and slicing (66); Regex features the `regex` crate lacks (50) |
| 1 | `src/main/commands/keybindings/` | caution | 13 | 100 | napi-rs | Insertion-ordered maps and object keys (1) |
| 1 | `src/server/platform/` | caution | 71 | 100 | napi-rs | State outside the arguments (globals, environment) (4); Callback-shaped APIs (1) |
| 1 | `src/core/plugin/state/` | caution | 104 | 95 | napi-rs | - |
| 1 | `src/main/onboarding/` | caution | 54 | 95 | napi-rs | Async and promises (6); Callback-shaped APIs (3) |
| 1 | `src/core/i18n/` | caution | 72 | 93 | napi-rs | Async and promises (9); Callback-shaped APIs (4) |
| 1 | `src/main/lib/` | caution | 28 | 91 | napi-rs | Async and promises (4) |
| 1 | `src/core/events/` | caution | 43 | 86 | napi-rs | Callback-shaped APIs (3); Insertion-ordered maps and object keys (2) |
| 1 | `src/core/` | ready | 75 | 83 | napi-rs | Reflection and prototypes (4); Insertion-ordered maps and object keys (1) |
| 1 | `src/renderer/routes/dashboard/layout/` | caution | 712 | 80 | napi-rs | Insertion-ordered maps and object keys (6); Exceptions (5) |
| 1 | `src/shared/utils/` | ready | 279 | 78 | napi-rs | Regex features the `regex` crate lacks (2); String offsets and slicing (1) |
| 1 | `src/preload/` | ready | 200 | 76 | napi-rs | Regexes built at runtime (1); Insertion-ordered maps and object keys (14) |
| 1 | `src/renderer/components/add-task/url-interpreters/` | ready | 304 | 69 | napi-rs | String offsets and slicing (7); Regex features the `regex` crate lacks (3) |
| 1 | `src/core/activity/` | ready | 573 | 67 | napi-rs | String offsets and slicing (1); Regex features the `regex` crate lacks (1) |
| 1 | `src/core/fs/` | ready | 248 | 66 | napi-rs | String offsets and slicing (9); Async and promises (10) |
| 1 | `src/core/probe/` | ready | 369 | 60 | napi-rs | Regex features the `regex` crate lacks (4); String offsets and slicing (1) |
| 1 | `src/core/plugin/manifest/` | caution | 502 | 44 | napi-rs | Regex features the `regex` crate lacks (4); String offsets and slicing (3) |
| 1 | `src/renderer/routes/plugins/lib/` | caution | 917 | 24 | napi-rs | String offsets and slicing (6); Regex features the `regex` crate lacks (3) |
| 1 | `src/main/cli/` | caution | 1299 | 6 | napi-rs | Regex features the `regex` crate lacks (10); String offsets and slicing (9) |
| 2 | `src/core/bridge/mappers/` | caution | 122 | 99 | napi-rs | Async and promises (2); Callback-shaped APIs (1) |
| 2 | `src/main/notifications/` | caution | 142 | 83 | napi-rs | Callback-shaped APIs (20); Dynamic typing (3) |
| 2 | `src/core/task/occurrences/` | caution | 77 | 82 | napi-rs | Async and promises (4); Callback-shaped APIs (3) |
| 2 | `src/core/speed-limit/` | ready | 185 | 79 | napi-rs | Date parsing (3); Callback-shaped APIs (6) |
| 2 | `src/core/stats/` | caution | 833 | 59 | napi-rs | String offsets and slicing (2); Callback-shaped APIs (16) |
| 2 | `src/main/core/` | ready | 528 | 59 | napi-rs | String offsets and slicing (1); Regex features the `regex` crate lacks (1) |
| 2 | `src/core/plugin/security/` | caution | 521 | 38 | napi-rs | Date parsing (6); Regex features the `regex` crate lacks (1) |
| 2 | `src/core/settings/` | caution | 1378 | 10 | napi-rs | String offsets and slicing (1); Async and promises (68) |
| 2 | `src/core/plugin/post/` | caution | 1669 | 5 | napi-rs | String offsets and slicing (4); Date parsing (1) |
| 2 | `src/core/inspector-activity/` | caution | 3128 | 0 | napi-rs | String offsets and slicing (3); Async and promises (48) |
| 2 | `src/core/plugin/finalize/` | caution | 3958 | 0 | napi-rs | Regex features the `regex` crate lacks (6); String offsets and slicing (2) |
| 2 | `src/core/proxy/` | caution | 920 | 0 | napi-rs | String offsets and slicing (22); Regex features the `regex` crate lacks (5) |
| 2 | `src/renderer/components/` | keep | 57491 | 0 | keep | String offsets and slicing (89); Date parsing (64) |
| 3 | `src/renderer/routes/dashboard/hooks/` | ready | 1 | 100 | napi-rs | - |
| 3 | `src/core/nat/` | caution | 102 | 95 | napi-rs | Async and promises (5); Callback-shaped APIs (3) |
| 3 | `src/renderer/components/onboarding/` | keep | 240 | 95 | keep | Async and promises (2); Exceptions (1) |
| 3 | `src/renderer/routes/migration/` | keep | 72 | 93 | keep | URL and encoding APIs (2); Class inheritance (1) |
| 3 | `src/renderer/routes/settings/` | keep | 240 | 86 | keep | URL and encoding APIs (16) |
| 3 | `src/renderer/components/notification-center/` | keep | 146 | 82 | keep | Async and promises (12); Callback-shaped APIs (6) |
| 3 | `src/core/plugin/network/` | caution | 228 | 65 | napi-rs | Regex features the `regex` crate lacks (1); Async and promises (19) |
| 3 | `src/core/geoip/` | caution | 520 | 47 | napi-rs | String offsets and slicing (4); Async and promises (43) |
| 3 | `src/renderer/routes/trackers/components/` | keep | 837 | 47 | keep | Intl and locale-aware strings (2); Date parsing (2) |
| 3 | `src/renderer/routes/dashboard/tiles/` | keep | 2433 | 0 | keep | Intl and locale-aware strings (3); String offsets and slicing (1) |
| 3 | `src/renderer/routes/plugins/` | keep | 6770 | 0 | keep | Date parsing (5); String offsets and slicing (4) |
| 4 | `src/renderer/routes/trackers/` | keep | 117 | 100 | keep | - |
| 4 | `src/renderer/windows/` | keep | 101 | 98 | keep | Insertion-ordered maps and object keys (1); URL and encoding APIs (1) |
| 4 | `src/renderer/components/desktop-kit/sidebar/` | keep | 138 | 97 | keep | - |
| 4 | `src/renderer/routes/dashboard/` | keep | 181 | 93 | keep | Async and promises (2); State outside the arguments (globals, environment) (2) |
| 4 | `src/main/nat/` | caution | 297 | 76 | napi-rs | Async and promises (16); Callback-shaped APIs (4) |
| 4 | `src/renderer/routes/notifications/` | keep | 357 | 63 | keep | Intl and locale-aware strings (1); Date parsing (1) |
| 4 | `src/core/plugin/registry/` | caution | 454 | 48 | napi-rs | Regex features the `regex` crate lacks (2); Async and promises (45) |
| 5 | `src/renderer/layouts/` | keep | 156 | 100 | keep | - |
| 5 | `src/core/notifications/` | ready | 342 | 77 | napi-rs | Callback-shaped APIs (6); Insertion-ordered maps and object keys (1) |
| 5 | `src/renderer/` | keep | 203 | 76 | keep | Async and promises (6); URL and encoding APIs (1) |
| 5 | `src/core/plugin/grants/` | caution | 172 | 67 | napi-rs | Async and promises (24); Callback-shaped APIs (10) |
| 5 | `src/core/plugin/` | caution | 1290 | 6 | napi-rs | String offsets and slicing (4); Async and promises (77) |
| 5 | `src/core/plugin/operations/` | caution | 1547 | 2 | napi-rs | String offsets and slicing (7); Async and promises (146) |
| 5 | `src/core/bridge-receiver/` | caution | 63287 | 0 | napi-rs | String offsets and slicing (216); Regex features the `regex` crate lacks (108) |
| 5 | `src/core/media/ytdlp/` | caution | 1868 | 0 | napi-rs | String offsets and slicing (9); Regex features the `regex` crate lacks (6) |
| 5 | `src/core/plugin/install/` | caution | 2400 | 0 | napi-rs | String offsets and slicing (6); Regex features the `regex` crate lacks (5) |
| 6 | `src/main/ipc/queries/` | caution | 12 | 100 | napi-rs | Async and promises (1) |
| 6 | `src/main/media/` | ready | 144 | 78 | napi-rs | String offsets and slicing (1); Regex features the `regex` crate lacks (1) |
| 6 | `src/main/ipc/commands/` | caution | 376 | 68 | napi-rs | Async and promises (32); Callback-shaped APIs (11) |
| 6 | `src/core/plugin/runtime/` | caution | 629 | 61 | napi-rs | Async and promises (33); Callback-shaped APIs (15) |
| 6 | `src/main/plugin/` | caution | 616 | 58 | napi-rs | Async and promises (32); State outside the arguments (globals, environment) (8) |
| 6 | `src/server/plugin/` | caution | 768 | 37 | napi-rs | String offsets and slicing (2); Regexes built at runtime (2) |
| 6 | `src/core/tracker/` | caution | 2040 | 0 | napi-rs | String offsets and slicing (8); Regex features the `regex` crate lacks (2) |
| 6 | `src/test-utils/` | caution | 2207 | 0 | napi-rs | String offsets and slicing (3); Date parsing (2) |
| 7 | `src/main/proxy/` | caution | 23 | 92 | napi-rs | Async and promises (3) |
| 7 | `src/core/host/` | caution | 251 | 82 | napi-rs | Async and promises (37); Callback-shaped APIs (4) |
| 7 | `src/core/host/runtime/` | caution | 645 | 68 | napi-rs | Callback-shaped APIs (42); Async and promises (15) |
| 7 | `src/core/host/commands/` | caution | 1263 | 40 | napi-rs | Async and promises (131); Callback-shaped APIs (41) |
| 8 | `src/main/commands/` | ready | 202 | 82 | napi-rs | Callback-shaped APIs (6); Insertion-ordered maps and object keys (3) |
| 8 | `src/server/routes/` | caution | 352 | 75 | napi-rs | Async and promises (33); Callback-shaped APIs (8) |
| 8 | `src/server/ipc/` | caution | 516 | 73 | napi-rs | Async and promises (53); Callback-shaped APIs (23) |
| 8 | `src/main/menu/` | caution | 683 | 57 | napi-rs | String offsets and slicing (2); Callback-shaped APIs (12) |
| 8 | `src/main/bridge/` | blocked | 10518 | 0 | napi-rs | String offsets and slicing (18); Regex features the `regex` crate lacks (9) |
| 8 | `src/server/` | caution | 13329 | 0 | napi-rs | String offsets and slicing (61); Regex features the `regex` crate lacks (26) |
| 9 | `src/main/menu/contributions/` | caution | 342 | 100 | napi-rs | - |
| 9 | `src/main/commands/definitions/` | caution | 231 | 92 | napi-rs | Async and promises (9) |
| 9 | `src/main/legacy-import/` | caution | 487 | 48 | napi-rs | Regex features the `regex` crate lacks (1); Async and promises (54) |
| 10 | `src/main/` | caution | 3184 | 0 | napi-rs | Async and promises (149); State outside the arguments (globals, environment) (102) |

### 2. @motrix/native-host (`packages/native-host`, portable, 2 test files)

| Full import wave | Unit | Status | Lines | Readiness | Bridge | Main risks |
| ---: | --- | --- | ---: | ---: | --- | --- |
| 9 | `packages/native-host/package-flatpak-companion.mjs` | blocked | 24396 | 0 | napi-rs | String offsets and slicing (170); Regex features the `regex` crate lacks (53) |
| 10 | `packages/native-host/build.mjs` | ready | 191 | 77 | napi-rs | String offsets and slicing (4); Async and promises (9) |

## npm dependencies

| Package | Units | Rust | Fit | Note |
| --- | ---: | --- | --- | --- |
| `vite` | 1 | - | none | Dev server or UI framework: keep in JS. |
| `electron` | 11 | ? | unknown |  |
| `write-file-atomic` | 9 | ? | unknown |  |
| `@motrix/mdxp` | 5 | ? | unknown |  |
| `@motrix/nat` | 4 | ? | unknown |  |
| `@motrix/plugin-manifest-schema` | 3 | ? | unknown |  |
| `@noble/hashes` | 3 | ? | unknown |  |
| `yauzl` | 3 | ? | unknown |  |
| `@motrix/torrent` | 2 | ? | unknown |  |
| `@noble/curves` | 2 | ? | unknown |  |
| `i18next` | 2 | ? | unknown |  |
| `vitest` | 2 | ? | unknown |  |
| `@electron/asar` | 1 | ? | unknown |  |
| `@fastify/static` | 1 | ? | unknown |  |
| `@fastify/websocket` | 1 | ? | unknown |  |
| `@jitl/quickjs-wasmfile-release-sync` | 1 | ? | unknown |  |
| `@testing-library/react` | 1 | ? | unknown |  |
| `app-builder-lib` | 1 | ? | unknown |  |
| `bittorrent-peerid` | 1 | ? | unknown |  |
| `electron-builder` | 1 | ? | unknown |  |
| `electron-updater` | 1 | ? | unknown |  |
| `elkjs` | 1 | ? | unknown |  |
| `esbuild` | 1 | ? | unknown |  |
| `libsodium-wrappers` | 1 | ? | unknown |  |
| `mmdb-lib` | 1 | ? | unknown |  |
| `proxy-chain` | 1 | ? | unknown |  |
| `quickjs-emscripten-core` | 1 | ? | unknown |  |
| `zustand` | 1 | ? | unknown |  |
| `zod` | 15 | serde, garde | partial | Schemas become types plus validation; error messages will differ. |
| `pino` | 4 | tracing | partial | Output format and the DEBUG namespace variable differ from tracing's. |
| `vscode-jsonrpc` | 3 | lsp-server, jsonrpsee | partial |  |
| `js-yaml` | 2 | saphyr, serde_yaml_ng | partial | Parsing is covered. No crate rewrites YAML while keeping comments and layout. |
| `fastify` | 1 | axum | partial | Middleware ports by hand. |
| `playwright` | 1 | chromiumoxide | partial | drives Chrome over CDP; the page API differs |
| `undici` | 5 | reqwest | good |  |
| `better-sqlite3` | 3 | rusqlite | good |  |
| `chokidar` | 2 | notify | good |  |
| `ajv` | 1 | jsonschema | good |  |
| `cross-spawn` | 1 | std::process, tokio::process | good |  |
| `uuid` | 1 | uuid, nanoid | good |  |
| `ws` | 1 | tokio-tungstenite | good |  |

Fit is a judgement; no row here was tested. An input in a note shows one known difference, not every one.

## Blocked

- `packages/native-host/package-flatpak-companion.mjs`: `vite` has no Rust equivalent.
- `src/main/bridge/`: Uses dynamic code (eval, code built at runtime or computed imports).

## Risk guide

- **String offsets and slicing** (High): Rust slices strings at UTF-8 byte offsets that fall on character boundaries. Convert offsets from the source's indexing units as needed and test with non-ASCII text.
- **Regex features the `regex` crate lacks** (High): Lookaround, backreferences and the `y` flag are not in the `regex` crate. Use `fancy-regex` for those patterns, or rewrite them, and test them on non-ASCII text: `\w`, `\b` and case-insensitive matching differ between engines even where a pattern compiles. JS `/i` without `u` never matches a non-ASCII letter to an ASCII one, Rust `(?i)` does (`ſ` matches `s`, the Kelvin sign `K` matches `k`): write `(?i-u)` or compare with `eq_ignore_ascii_case`.
- **Regexes built at runtime** (High): Patterns come from data or config, in the original language's regex syntax. Rust regex syntax differs, so user-visible behavior can change. Pin it with tests on real patterns.
- **Dynamic code (eval, code built at runtime, computed import)** (High): eval, code built and run at runtime, and computed imports have no Rust equivalent. Keep this part in the original language or replace it with an explicit registry.
- **Dynamic typing** (Medium): Values whose shape is checked at runtime need an explicit Rust enum or `serde_json::Value`.
- **Insertion-ordered maps and object keys** (Medium): JS Map, Set and object keys keep insertion order. `HashMap` does not: use `indexmap` wherever order reaches output. With serde_json's `preserve_order`, `Map::remove` swaps the last key into the hole: use `shift_remove` for JS `delete`. Sort with `js::sort` when a comparator can return NaN: the order then depends on V8's algorithm.
- **Exceptions** (Low): Represent source exceptions with `Result`. Preserve the original exception type and message when errors cross the bridge.
- **Async and promises** (Medium): Promises become futures. Bridge with napi-rs `async fn` or `wasm-bindgen-futures`, or keep the async shell in JS and port the sync core.
- **Generators** (Medium): Lazy generators become iterators, or return a collected Vec across the bridge.
- **Class inheritance** (Medium): Class hierarchies become traits plus composition; `instanceof` checks become enums.
- **Reflection and prototypes** (Medium): Proxy, Reflect, Symbol and prototype tricks need a redesign, not a translation.
- **Callback-shaped APIs** (Medium): Function-typed parameters and methods cross the bridge on every call. Keep boundaries coarse: pass data in, get data out.
- **Number semantics** (Low): JS numbers are f64; bitwise ops truncate to i32; parseInt is lenient. Pick Rust integer types deliberately. Printing differs: `${n}` gives `1e+21`, `1e-7` and `0` for -0 where Rust's `{}` does not, so use `js::number_to_string`. `Math.round` rounds halves up (-2.5 gives -2), Rust's `round` away from zero: use `js::math_round`. `toFixed` rounds exact halves up ((2.5).toFixed(0) is "3"), Rust's `{:.0}` to even.
- **JSON round-trips** (Low): JSON.stringify key order and number formatting must match `serde_json` output if the result is user-visible.
- **Clock and random numbers** (Low): Results that depend on the time or on random numbers differ on every run, so a plain recording cannot pin them down. Record with `record --pin-clock` (TS/JS with the napi bridge, Python): `Date.now()`, `new Date()` and `Math.random` (`time.time`, `datetime.now`, `random` and `uuid.uuid4`) then return fixed values during record, diff and gate, and the port reads the same ones from `src/port/pinned.rs` (`now_ms()`, `random()`, `uuid4(real)`, a documented mulberry32). Or pass the time and the seed in as parameters.
- **Intl and locale-aware strings** (High): `Intl.Segmenter`, `Intl.Collator`, `normalize` and the `toLocale*` methods run on the engine's ICU data. ICU4X (`icu_segmenter`, `icu_collator`, `icu_normalizer`) covers them, but engines still differ at the edges: V8 splits a katakana compound such as "ドラゴンクエスト" with its CJK dictionary where ICU4X keeps it whole. Record CJK, Thai and accented inputs, and list a difference you accept in `known-diffs.jsonl`.
- **Date parsing** (High): `Date.parse` and `new Date(string)` accept implementation-defined formats: V8 takes `Wed, 25 Nov 2026 10:00:00 GMT`, `May 1, 21` and `Wed Sep 1 2021 08:43:51 (Coordinated Universal Time)`, rolls `2026-02-30` over to 2 March, and reads a date-time without a zone in local time. No crate parses the same set. Port the formats the data really holds, and test them with a generator of date strings, not only the recorded cases: dates inside other encodings rarely come out of `record` or `fuzz`.
- **URL and encoding APIs** (Medium): `new URL` and `URLSearchParams` follow the WHATWG URL standard: the `url` crate does too (`host` with a default port dropped, IDNA to Punycode, `query_pairs` for `searchParams`). `atob` validates its input before decoding, `TextDecoder` replaces bad UTF-8 and drops a leading BOM, `btoa` takes Latin-1: port each exactly, and record malformed inputs.
- **State outside the arguments (globals, environment)** (Medium): A function that reads or changes a module, package or global variable, or reads the environment, does not depend on its arguments alone: a port owns a second copy of the variable (other code of the source module no longer sees its changes) and a recording holds this machine's value. `bridge` keeps such an export in the source language; port it together with the state, or pass the state in as a parameter.

`js::` is the crate's `src/js.rs`. `bridge` leaves it out when no function needs it for its arguments or result. To get it, create it empty and run `rust-anything refresh <crate>`.
