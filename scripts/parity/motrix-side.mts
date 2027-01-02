//! Parity harness: computes the values Motrix's own TypeScript produces, so
//! `rotrix-parity` can be diffed against them case by case.
//!
//! The Motrix modules are imported from the checkout given in `MOTRIX_DIR`, so
//! the expectations come from the original code rather than from a copy of it.
//!
//! Usage: tsx --tsconfig "$MOTRIX_DIR/tsconfig.json" scripts/parity/motrix-side.mts <out-dir>

import { mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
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
const mediaUrlMod = await load('src/shared/lib/media-url.ts')
const downloadSourceMod = await load('src/shared/lib/download-source.ts')
const sourceAdmissionMod = await load('src/core/task/source-admission.ts')
const hlsMod = await load('src/core/media/hls-parser.ts')
const dashMod = await load('src/core/media/dash-parser.ts')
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

const mediaUrls = [
  'https://www.youtube.com/watch?v=dQw4w9WgXcQ',
  'https://youtube.com/watch?v=dQw4w9WgXcQ&list=PL123&t=42s',
  'https://m.youtube.com/watch?v=abc_123-XYZ',
  'https://music.youtube.com/watch?v=abcDEF12345',
  'https://www.youtube.com/shorts/abc123',
  'https://www.youtube.com/live/abc123',
  'https://www.youtube.com/embed/abc123',
  'https://www.youtube.com/v/abc123',
  'https://www.youtube.com/shorts/abc123/',
  'https://youtu.be/dQw4w9WgXcQ',
  'https://youtu.be/dQw4w9WgXcQ?t=5',
  'https://youtu.be/',
  'https://www.youtube.com/embed/abc123?autoplay=1',
  'https://www.youtube-nocookie.com/embed/abc123',
  'https://www.youtube-nocookie.com/',
  'https://www.youtube.com/watch?v=',
  'https://www.youtube.com/watch?list=PL123',
  'https://www.youtube.com/feed/subscriptions',
  'https://www.youtube.com/results?search_query=rust',
  'https://www.youtube.com/@somechannel',
  'https://www.youtube.com/watch.mp4',
  'https://www.youtube.com/',
  'https://vimeo.com/123456789',
  'https://vimeo.com/123456789/abcdef123',
  'https://vimeo.com/channels/staffpicks/123456789',
  'https://vimeo.com/groups/name/videos/123456789',
  'https://vimeo.com/showcase/12345/video/67890',
  'https://vimeo.com/not-a-video',
  'https://player.vimeo.com/video/123456789',
  'https://player.vimeo.com/123456789',
  'https://www.dailymotion.com/video/x8abc12',
  'https://www.dailymotion.com/embed/video/x8abc12',
  'https://dai.ly/x8abc12',
  'https://www.twitch.tv/videos/123456789',
  'https://www.twitch.tv/someone/clip/SomeClip',
  'https://clips.twitch.tv/SomeClip',
  'https://www.twitch.tv/someone',
  'https://www.tiktok.com/@someone/video/1234567890',
  'https://www.tiktok.com/@someone',
  'https://www.instagram.com/reel/ABC123_-/',
  'https://www.instagram.com/p/ABC123/',
  'https://www.facebook.com/watch?v=1234567890',
  'https://www.facebook.com/watch/',
  'https://www.facebook.com/watch',
  'https://www.facebook.com/someone/videos/1234567890',
  'https://www.facebook.com/reel/123456789',
  'https://www.facebook.com/someone/posts/123',
  'https://www.nicovideo.jp/watch/sm12345678',
  'https://www.nicovideo.jp/watch/12345678',
  'https://www.nicovideo.jp/watch/abc',
  'https://rutube.ru/video/0123456789abcdef0123456789abcdef/',
  'https://rutube.ru/video/short/',
  'https://www.loom.com/share/0123456789abcdef0123456789abcdef',
  'https://www.loom.com/embed/0123456789abcdef0123456789abcdef',
  'https://www.loom.com/my-videos',
  'https://www.ted.com/talks/some_speaker_title',
  'https://www.ted.com/speakers/someone',
  'https://www.bilibili.com/video/BV1xx411c7mD',
  'https://www.bilibili.com/video/av170001',
  'https://m.bilibili.com/video/BV1xx411c7mD',
  'https://www.bilibili.com/bangumi/play/ep12345',
  'https://www.bilibili.com/bangumi/play/ss678',
  'https://www.bilibili.com/read/cv123',
  'https://player.bilibili.com/player.html?bvid=BV1xx411c7mD',
  'https://player.bilibili.com/player.html?aid=170001',
  'https://player.bilibili.com/player.html?bvid=bad',
  'https://player.bilibili.com/player.html',
  'https://example.com/files/report.pdf',
  'https://example.com/files/archive.tar.gz',
  'https://example.com/files/CLIP.MP4',
  'https://example.com/download?file=video.mkv',
  'https://example.com/files/a%20b.mp4',
  'https://example.com/files/a%2Fb.mp4',
  'https://example.com/folder.mp4/file',
  'https://example.com/.hidden',
  'https://github.com/owner/repo/releases/download/v1.2.3/tool-linux.tar.gz',
  'https://github.com/owner/repo/releases/latest/download/tool.dmg',
  'https://github.com/owner/repo/releases/tag/v1.2.3',
  'https://github.com/owner/repo/blob/main/README.md',
  'https://rr1---sn-abc.googlevideo.com/videoplayback?expire=1&id=o-abc',
  'https://googlevideo.com/videoplayback',
  'https://googlevideo.com/other',
  'https://example.com/video.m3u8',
  'https://example.com/manifest.mpd',
  'https://example.com/index.html',
  'https://example.com/',
  'https://example.com',
  'https://user:pass@youtube.com/watch?v=abc',
  'https://user@example.com/file.mp4',
  'ftp://example.com/file.mp4',
  'magnet:?xt=urn:btih:0123456789abcdef',
  'not a url',
  '',
  'https://example.com/%zz/a.mp4',
  'https://example.com/100%/a',
  'file:///tmp/video.mp4',
  'http://example.com:8080/files/movie.webm',
  'https://WWW.YouTube.COM/watch?v=abc123',
  'https://www.youtube.com./watch?v=abc123',
  'https://notyoutube.com/watch?v=abc123',
  'https://youtube.com.evil.example/watch?v=abc123',
  'https://sub.vimeo.com/123',
  'https://example.com/a.TS',
  'https://example.com/torrent.torrent',
  'https://soundcloud.com/artist/track',
  'https://on.soundcloud.com/abc',
  'https://www.reddit.com/r/rust/',
  'https://redd.it/abc',
  'https://x.com/user/status/123',
  'https://t.co/abc',
  'https://vk.com/video-123_456',
  'https://ok.ru/video/123',
  'https://www.pinterest.com/pin/123/',
  'https://pin.it/abc',
  'https://streamable.com/abc',
  'https://bandcamp.com/track/abc',
  'https://www.mixcloud.com/user/show/',
  'https://archive.org/details/abc',
  'https://imgur.com/abc',
  'https://9gag.com/gag/abc',
  'https://www.linkedin.com/posts/abc',
  'https://www.wistia.com/medias/abc',
  'https://rumble.com/v123-abc.html',
  'https://odysee.com/@abc:1/video',
  'https://bitchute.com/video/abc',
  'https://peertube.fr/w/abc',
  'https://media.ccc.de/v/abc',
  'https://www.snapchat.com/add/abc',
  'https://likee.video/@abc',
  'https://www.instagram.com/',
  'https://www.tiktok.com/',
]

const hash = 'a03e3f9a05341aa336e9d9d3f06b33cddafe0bdc'
const hex20 = 'a'.repeat(40)
const v2 = `1220${'b'.repeat(64)}`
const longUnicode = '界'.repeat(2000)
const downloadSources = [
  'https://example.com/a.bin',
  'http://example.com',
  'http://example.com/',
  'HTTPS://EXAMPLE.COM:443/a',
  'https://example.com:8443/a?b=c#d',
  'http://example.com:80/a',
  'https://example.com/a//b?x=%2f&x=%2F&empty=&plus=+&space=%20&nested=%252F',
  'HTTPS://EXAMPLE.COM:443/文件?键=值&sig=a%2Fb%5Cc',
  'https://例子.测试/a',
  'https://example.com/a?x=one\\two',
  'https://example.com/a?x=%00%0D%0A#view',
  'http://[::1]:8080/file',
  'http://[::1]/file',
  'http://[2001:db8::1]:443/x',
  'ftp://example.com/file.zip',
  'https://example.com./a',
  'https://example.com',
  'https://example.com?',
  'https://example.com/?',
  'https://example.com/?a=b',
  'https://example.com/#frag',
  'https://example.com/a#',
  'https://example.com/a#a?b',
  'https://a/a b',
  'https://a/a<b',
  'https://a/a>b',
  'https://a/a"b',
  'https://a/a`b',
  'https://a/a{b}',
  'https://a/a|b',
  'https://a/a^b',
  'https://a/file%ZZ',
  'https://a/100%/a',
  'https://a/%',
  'https://a/%2',
  'https://a/%2f%2F',
  'https://a/a/../b',
  'https://a/%2e%2e/b',
  'https://a/./b',
  'https://a/dir\\file',
  'https://good.test\\@other.test/a',
  'https://a/dir\\file?sig=%2f+%252F',
  'http://127.1/a',
  'http://0x7f000001/a',
  'http://127.0.0.1/a',
  'http://2130706433/a',
  'https://user:pass@a/f',
  'https://@a/f',
  'https://user@a/f',
  'https://a@b@c/f',
  'file:///tmp/a',
  'ftps://a/f',
  'sftp://a/f',
  'javascript:alert(1)',
  'data:text/plain,hi',
  'example.com/a',
  '/relative/path',
  '',
  '   ',
  ' https://a/f',
  'https://a/f ',
  'https://a:70000/f',
  'https://a:0/f',
  'https://a:65535/f',
  'https://a:/f',
  'https://[:::1]/a',
  'https://[::1/a',
  'https:/example.com/a',
  'https:example.com/a',
  'https:////example.com/a',
  'https:///example.com/a',
  'https://',
  'https://?x',
  'https://#x',
  'mailto:a@b.c',
  'https://a/\tfile',
  'https://a/\u007ffile',
  'https://a/a\u0085b',
  `https://example.com/${longUnicode}`,
  `https://example.com/?q=${longUnicode}`,
  `https://example.com/#${longUnicode}`,
  `magnet:?xt=urn:btih:${hash}`,
  `magnet:?xt=urn:btih:${hex20}&tr=x&tr=y`,
  `MAGNET:?xt=urn:btih:${hash.toUpperCase()}`,
  'magnet:?xt=urn:btih:MFRGGZDFMZTWQ2LKNNWG23TPOBYXE43U',
  `magnet:?xt=urn:btmh:${v2}`,
  `magnet:?xt=urn:btih:${hash}&xt=urn:btmh:${v2}`,
  `magnet:?xt=urn:btih:${hash}&dn=name&so=1-2,4`,
  'magnet:?xt=urn:btih:bad',
  `magnet:?xt=urn:btih:${hash}#frag`,
  'magnet:?dn=name',
  `magnet:?xt=urn:btih:${hash}&so=2-1`,
  `magnet:?xt=urn:btih:${hash}&so=1&so=2`,
  `magnet:?xt=urn:btih:${hash}&tr=%ZZ`,
  `magnet:?xt=urn:btih:${hash}&xt=urn:btih:${'c'.repeat(40)}`,
  `magnet:?xt=urn:btih:${'%20'}${hash}`,
  `magnet:?xt=urn:btih:${hash}${'%0A'}`,
  `magnet:?xt=urn:btih:${hash}&x.pe=1.2.3.4:6881`,
  `magnet:?xt=urn:btih:${hash}&ws=https%3A%2F%2Fcdn.example%2Ff`,
  `magnet:?xt=urn:btih:${hash}&unknown=1`,
  `magnet:?xt=urn:btfmt:${hash}`,
  `magnet:?xt=urn:btih:${hash}&dn=%E7%95%8C`,
]
const sourceLists = [
  ['https://a/f.bin'],
  ['https://a/f.bin', 'http://b/f.bin', 'https://c/f.bin'],
  ['https://a/f.bin', 'ftp://b/f.bin'],
  [`magnet:?xt=urn:btih:${hash}`],
  [`magnet:?xt=urn:btih:${hash}`, 'https://a/f.bin'],
  ['https://a/f.bin', 'javascript:alert(1)'],
  ['https://a/f.bin', 'magnet:?xt=urn:btih:bad'],
  [],
  Array.from({ length: 129 }, (_, index) => `https://a/${index}.bin`),
  Array.from({ length: 128 }, (_, index) => `https://a/${index}.bin`),
  ['ftp://a/f.bin', 'ftps://b/f.bin'],
  ['https://a/f.bin', 'https://a/f.bin?a=1'],
]

const mediaFixtureDir = path.join(import.meta.dirname, 'fixtures', 'media')
const mediaFixtures = readdirSync(mediaFixtureDir).sort()
const hlsFixtures = mediaFixtures.filter((name) => name.endsWith('.m3u8'))
const dashFixtures = mediaFixtures.filter((name) => name.endsWith('.mpd'))
const HLS_BASE = 'https://h.example/hi/index.m3u8'
const DASH_BASE = 'https://cdn.example/streams/m.mpd'
// Uint8Array IVs must travel as plain arrays so both sides serialise the same.
const plain = (value: unknown): unknown =>
  JSON.parse(JSON.stringify(value, (_key, item) => (item instanceof Uint8Array ? Array.from(item) : item)))

const hlsCases = hlsFixtures.map((name) => ({
  name,
  text: readFileSync(path.join(mediaFixtureDir, name), 'utf8'),
  url: HLS_BASE,
}))
const dashCases = dashFixtures.map((name) => ({
  name,
  text: readFileSync(path.join(mediaFixtureDir, name), 'utf8'),
  url: DASH_BASE,
}))

caseFile.hls = hlsCases.map(({ name, text, url }) => ({ name, text, url }))
caseFile.dash = dashCases.map(({ name, text, url }) => ({ name, text, url }))
expected.hlsMaster = hlsCases.map(({ text, url }) => {
  try {
    return hlsMod.parseHlsMaster(text, url)
  } catch (error) {
    return { error: error.code ?? 'unknown' }
  }
})
expected.hlsMedia = hlsCases.map(({ text, url }) => {
  try {
    return plain(hlsMod.parseHlsMedia(text, url))
  } catch (error) {
    return { error: error.code ?? 'unknown' }
  }
})
expected.dash = dashCases.map(({ text, url }) => {
  try {
    const plans = dashMod.parseDash(text, url)
    return plain(plans)
  } catch (error) {
    return { error: error.code ?? 'unknown' }
  }
})

caseFile.downloadSources = downloadSources
caseFile.sourceLists = sourceLists
expected.downloadSources = downloadSources.map((uri) =>
  downloadSourceMod.analyzeDownloadSource(uri)
)
expected.sourceLists = sourceLists.map((uris) => {
  try {
    return { status: 'ok', sources: sourceAdmissionMod.admitDownloadSources(uris) }
  } catch (error) {
    return { status: 'error', details: error.details }
  }
})

caseFile.traySpeed = traySpeedCases
caseFile.trayPolicy = trayPolicyCases
caseFile.traySvg = traySvgCases
caseFile.mediaUrls = mediaUrls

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

expected.mediaClassify = mediaUrls.map((value) => mediaUrlMod.classifyMediaUrl(value))
expected.mediaSite = mediaUrls.map((value) => mediaUrlMod.isMediaSiteUrl(value))
expected.mediaYouTube = mediaUrls.map((value) => mediaUrlMod.isYouTubeUrl(value))

writeFileSync(path.join(outDir, 'cases.json'), JSON.stringify(caseFile))
writeFileSync(path.join(outDir, 'expected.json'), JSON.stringify(expected))
writeFileSync(path.join(outDir, 'catalog-expected.json'), JSON.stringify(catalog))
console.log(
  `motrix-side: ${caseFile.format.length} format, ${caseFile.window.length} window, ${caseFile.limits.length} limit, ${caseFile.progress.length} progress, ${caseFile.share.length} share cases, ${mediaUrls.length} media URLs, ${catalog.commands.length}/${catalog.queries.length}/${catalog.events.length} channels`
)
