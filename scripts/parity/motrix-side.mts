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

const caseFile = {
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

writeFileSync(path.join(outDir, 'cases.json'), JSON.stringify(caseFile))
writeFileSync(path.join(outDir, 'expected.json'), JSON.stringify(expected))
writeFileSync(path.join(outDir, 'catalog-expected.json'), JSON.stringify(catalog))
console.log(
  `motrix-side: ${caseFile.format.length} format, ${caseFile.window.length} window, ${caseFile.limits.length} limit cases, ${catalog.commands.length}/${catalog.queries.length}/${catalog.events.length} channels`
)
