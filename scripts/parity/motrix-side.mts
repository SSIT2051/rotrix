//! Parity harness: computes the values Motrix's own TypeScript produces, so
//! `rotrix-parity` can be diffed against them case by case.
//!
//! The Motrix modules are imported from the checkout given in `MOTRIX_DIR`, so
//! the expectations come from the original code rather than from a copy of it.
//!
//! Usage: tsx --tsconfig "$MOTRIX_DIR/tsconfig.json" scripts/parity/motrix-side.mts <out-dir>

import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { pathToFileURL } from 'node:url'

const motrixDir = process.env.MOTRIX_DIR ?? path.resolve('..', 'motrix')
const outDir = process.argv[2] ?? '/tmp/rotrix-parity'
mkdirSync(outDir, { recursive: true })

async function load(rel: string) {
  return import(pathToFileURL(path.join(motrixDir, rel)).href)
}

const formatMod = await load('src/shared/utils/format-bytes.ts')
const limitsMod = await load('src/core/speed-limit/effective-limits.ts')
const progressMod = await load('src/shared/utils/media-progress.ts')
const shareMod = await load('src/shared/utils/share-ratio.ts')
const trayIconMod = await load('src/main/platform/tray-icon.ts')
const traySpeedMod = await load('src/main/platform/tray-speedometer.ts')
const trayPolicyMod = await load('src/main/platform/desktop-background-policy.ts')
const commands = (await load('src/shared/protocol/commands.ts')).Commands
const queries = (await load('src/shared/protocol/queries.ts')).Queries
const events = (await load('src/shared/protocol/events.ts')).Events

const byteValues: (number | string)[] = [
  0, 1, 999, 1000, 1023, 1024, 1500, 1048576, 3145728, 999999999, 1e12, 1e15,
  1e18, Number.MAX_SAFE_INTEGER, 1.5, 0.5, -100, 123.999, '123', '00123', 'abc', '',
]
const unitSystems = ['decimal', 'binary']
const decimals = [0, 1, 2]

const formatCases: unknown[] = []
for (const bytes of byteValues) {
  for (const unitSystem of unitSystems) {
    for (const d of decimals) formatCases.push({ bytes, unitSystem, decimals: d })
  }
}

const schedules = [
  { enabled: false, from: '23:00', to: '07:00', days: [] as number[] },
  { enabled: true, from: '23:00', to: '07:00', days: [] as number[] },
  { enabled: true, from: '08:00', to: '18:00', days: [1, 2, 3, 4, 5] },
  { enabled: true, from: '09:30', to: '09:30', days: [] as number[] },
  { enabled: true, from: '00:00', to: '00:01', days: [0] },
  { enabled: true, from: '22:00', to: '06:00', days: [5, 6] },
]
const times = []
for (const weekday of [0, 1, 5, 6]) {
  for (const hour of [0, 6, 7, 9, 12, 18, 22, 23]) {
    for (const minute of [0, 29, 30, 59]) times.push({ weekday, hour, minute })
  }
}

const windowCases = []
for (const schedule of schedules) {
  for (const now of times) {
    windowCases.push({
      schedule,
      now,
      expected: limitsMod.withinWindow(
        new Date(2026, 0, 4 + now.weekday, now.hour, now.minute),
        schedule
      ),
    })
  }
}

const profiles = [
  { download: 0, upload: 0 },
  { download: 1048576, upload: 65536 },
  { download: 512 * 1024, upload: 64 * 1024 },
]
const limitCases = []
for (const turtle of ['off', 'on', 'auto']) {
  for (const base of profiles) {
    for (const alt of profiles) {
      for (const schedule of schedules.slice(0, 3)) {
        for (const adaptive of [
          { enabled: false, linkDown: 0, linkUp: 0, headroomPercent: 80 },
          { enabled: true, linkDown: 10485760, linkUp: 2097152, headroomPercent: 80 },
          { enabled: true, linkDown: 0, linkUp: 0, headroomPercent: 50 },
        ]) {
          const settings = {
            base,
            alt,
            turtle,
            auto: {
              schedule,
              videoApp: { enabled: true, processNames: ['vlc'] },
              adaptive,
            },
          }
          for (const now of times.slice(0, 4)) {
            for (const videoAppRunning of [false, true]) {
              const ctx = {
                now: new Date(2026, 0, 4 + now.weekday, now.hour, now.minute),
                videoAppRunning,
              }
              limitCases.push({
                settings,
                now,
                videoAppRunning,
                expected: limitsMod.computeEffectiveLimits(settings, ctx),
              })
            }
          }
        }
      }
    }
  }
}

// Media-progress maths: the numbers the Downloads list shows must not move.
const phases = [
  'preparing',
  'downloading',
  'decrypting',
  'assembling',
  'muxing',
  'renaming',
]
const kinds = ['direct', 'bt', 'hls', 'mux']
const statuses = [
  'queued',
  'fetching_metadata',
  'metadata_ready',
  'downloading',
  'finalizing',
  'seeding',
  'paused',
  'completed',
  'error',
  'removed',
]
const numericCases = [0, 0.25, 0.5, 0.9999, 1, -1, 2, 'NaN', 'Infinity', '-Infinity']
// `undefined`, not `null`: Motrix's optional field, and its guards throw on null.
const mediaSnapshots: unknown[] = [undefined]
for (const phase of phases) {
  for (const progress of [0, 0.5, 1]) {
    for (const muxProgress of [null, 0, 0.4, 1]) {
      mediaSnapshots.push({
        version: 1,
        phase,
        download: {
          progress,
          completedParts: progress === 1 ? 4 : 2,
          totalParts: 4,
          totalBytes: progress === 1 ? 4096 : null,
        },
        muxProgress,
        outputBytes: muxProgress === 1 ? 8192 : null,
      })
    }
  }
}
function decode(value: unknown): number {
  if (value === 'NaN') return Number.NaN
  if (value === 'Infinity') return Number.POSITIVE_INFINITY
  if (value === '-Infinity') return Number.NEGATIVE_INFINITY
  return value as number
}
const progressCases: unknown[] = []
for (const kind of kinds) {
  for (const status of statuses) {
    for (const mediaProgress of mediaSnapshots) {
      const task = {
        kind,
        status,
        progress: 0.5,
        totalBytes: 4096,
        downloadSpeed: 1024,
        etaSeconds: 4,
        sizeWhenDone: 8192,
        mediaProgress,
      }
      progressCases.push(task)
    }
  }
}
for (const progress of numericCases) {
  for (const totalBytes of numericCases) {
    for (const downloadSpeed of numericCases) {
      progressCases.push({
        kind: 'direct',
        status: 'downloading',
        progress: decode(progress),
        totalBytes: decode(totalBytes),
        downloadSpeed: decode(downloadSpeed),
        etaSeconds: decode(progress),
        sizeWhenDone: decode(totalBytes),
        mediaProgress: undefined,
      })
    }
  }
}
const pureProgressCases: unknown[] = []
for (const progress of numericCases) pureProgressCases.push(progress)
const segmentCases: unknown[] = []
for (const downloaded of [0, 1, 5, 10, 11])
  for (const total of [0, 10, 100])
    for (const completed of [false, true]) segmentCases.push({ downloaded, total, completed })
const shareCases: unknown[] = []
for (const uploaded of numericCases.slice(0, 8))
  for (const total of [0, 1, 2, 100, 'Infinity', 'NaN'])
    shareCases.push({ uploaded: decode(uploaded), total: decode(total) })

const caseFile = {
  progress: progressCases,
  share: shareCases,
  pureProgress: pureProgressCases,
  segment: segmentCases,
  format: formatCases,
  window: windowCases.map(({ schedule, now }) => ({ schedule, now })),
  limits: limitCases.map(({ settings, now, videoAppRunning }) => ({
    settings,
    now,
    videoAppRunning,
  })),
}

const expected = {
  format: formatCases.map((c) =>
    formatMod.formatBytes(c.bytes as never, {
      unitSystem: c.unitSystem as never,
      decimals: c.decimals as never,
    })
  ),
  speed: formatCases.map((c) =>
    bits(formatMod.formatSpeed(c.bytes as never, c.unitSystem as never))
  ),
  speedLimit: formatCases.map((c) =>
    formatMod.formatSpeedLimit(c.bytes as never, c.unitSystem as never)
  ),
  window: windowCases.map((c) => c.expected),
  limits: limitCases.map((c) => c.expected),
  progress: progressCases.map((task) => ({
    downloadProgress: progressMod.getDownloadProgress(task),
    stageProgress: progressMod.getStageProgress(task),
    isMediaProcessing: progressMod.isMediaProcessing(task),
    mediaPhaseLabel: progressMod.getMediaPhaseLabel(task),
    outputSize: progressMod.getOutputSize(task),
    progressSortValue: progressMod.getProgressSortValue(task),
    transferMetrics: progressMod.getTransferMetrics(task),
  })),
  pureProgress: pureProgressCases.map((value) => progressMod.finiteProgress(value)),
  segment: segmentCases.map((c) =>
    progressMod.segmentFraction(c.downloaded, c.total, c.completed)
  ),
  percent: pureProgressCases.map((value) => progressMod.mediaProgressPercent(value)),
  share: shareCases.map((c) => shareMod.shareRatio(c.uploaded, c.total)),
}

function bits(value: string) {
  return value
}

function flattenKeys(value: unknown, prefix = '', out: string[] = []): string[] {
  if (value && typeof value === 'object') {
    for (const [key, child] of Object.entries(value as Record<string, unknown>)) {
      const next = prefix ? `${prefix}.${key}` : key
      if (child && typeof child === 'object' && !Array.isArray(child)) {
        flattenKeys(child, next, out)
      } else {
        out.push(next)
      }
    }
  }
  return out
}

const localeDir = path.join(motrixDir, 'src/shared/locales')
const localeFiles = readFileSync
  .call(null, path.join(motrixDir, 'src/shared/constants/locales.ts'), 'utf8')
  .match(/'[a-z]{2}(?:-[A-Z]{2})?'/g)
const locales = [...new Set((localeFiles ?? []).map((s) => s.slice(1, -1)))].sort()
const enUS = JSON.parse(readFileSync(path.join(localeDir, 'en-US.json'), 'utf8'))

const catalog = {
  commands: Object.values(commands as Record<string, string>).sort(),
  queries: Object.values(queries as Record<string, string>).sort(),
  events: Object.values(events as Record<string, string>).sort(),
  locales,
  enUSKeys: flattenKeys(enUS).sort(),
}

// ── Tray: speed labels, background policy and the macOS speedometer SVG ──
const traySpeedValues = [
  0, 1, 512, 999, 1000, 1023, 1024, 1500, 1536, 999_999, 1_048_576, 1_500_000,
  1_048_575, 1_048_576 * 1023.5, 2.5e6, 1e9, 1.5e12, 1e15, 0.4, 0.5, 1024 * 1024 * 1024,
]
const traySpeedCases: unknown[] = []
for (const bytes of traySpeedValues) {
  for (const unitSystem of unitSystems) traySpeedCases.push({ bytes, unitSystem })
}

const trayPolicyCases: unknown[] = []
for (const platform of ['darwin', 'win32', 'linux']) {
  for (const runMode of [1, 2, 3]) {
    for (const lightweightMode of [false, true]) {
      trayPolicyCases.push({ lightweightMode, platform, runMode })
    }
  }
}

const traySvgCases = [
  { uploadSpeed: 0, downloadSpeed: 0, unitSystem: 'binary' },
  { uploadSpeed: 1536, downloadSpeed: 1_500_000, unitSystem: 'binary' },
  { uploadSpeed: 1_500_000, downloadSpeed: 2_500_000, unitSystem: 'decimal' },
  { uploadSpeed: 1024 * 1024 * 1024, downloadSpeed: 1e15, unitSystem: 'binary' },
  { uploadSpeed: 0.4, downloadSpeed: 1023, unitSystem: 'decimal' },
]

caseFile.traySpeed = traySpeedCases
caseFile.trayPolicy = trayPolicyCases
caseFile.traySvg = traySvgCases

expected.traySpeed = traySpeedCases.map((c) =>
  trayIconMod.formatSpeed(
    c.bytes,
    c.unitSystem
  )
)
expected.trayPolicy = trayPolicyCases.map((c) =>
  trayPolicyMod.resolveDesktopBackgroundPolicy(c)
)
expected.traySvg = traySvgCases.map((c) =>
  traySpeedMod.buildSpeedometerSvg(
    '<g id="icon"/>',
    c.uploadSpeed,
    c.downloadSpeed,
    c.unitSystem
  )
)

writeFileSync(path.join(outDir, 'cases.json'), JSON.stringify(caseFile))
writeFileSync(path.join(outDir, 'expected.json'), JSON.stringify(expected))
writeFileSync(path.join(outDir, 'catalog-expected.json'), JSON.stringify(catalog))
console.log(
  `motrix-side: ${caseFile.format.length} format, ${caseFile.window.length} window, ${caseFile.limits.length} limit, ${caseFile.progress.length} progress, ${caseFile.share.length} share cases, ${catalog.commands.length}/${catalog.queries.length}/${catalog.events.length} channels`
)
