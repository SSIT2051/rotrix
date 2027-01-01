// Capture a renderer route as a screenshot plus its #root markup.
//
//   node scripts/ui-port/capture.mjs --base http://127.0.0.1:29300 --out /tmp/ui/ref
//   node scripts/ui-port/capture.mjs --base http://127.0.0.1:29100 --out /tmp/ui/port --route /next
//
// Motrix's renderer is served statically and expects the API elsewhere, so
// `--api` proxies its `/rpc/*` and `/api/*` calls (WebSockets included) to a
// running rotrixd. That way reference and port render the same data.
import { createRequire } from 'node:module'
import { mkdirSync, writeFileSync } from 'node:fs'

// Playwright is not a dependency of this crate; point PLAYWRIGHT_HOME at a
// directory that has it installed (for example the Motrix checkout).
const require = createRequire(`${process.env.PLAYWRIGHT_HOME ?? process.cwd()}/noop.js`)
const { chromium } = require('playwright')

const args = Object.fromEntries(
  process.argv.slice(2).reduce((pairs, value, index, all) => {
    if (value.startsWith('--')) pairs.push([value.slice(2), all[index + 1]])
    return pairs
  }, [])
)

const base = args.base ?? 'http://127.0.0.1:29300'
const api = args.api ?? null
const out = args.out ?? '/tmp/ui/ref'
const routes = (args.routes ?? args.route ?? '/').split(',')
const width = Number(args.width ?? 1280)
const height = Number(args.height ?? 800)
mkdirSync(out, { recursive: true })

const browser = await chromium.launch()
const context = await browser.newContext({
  viewport: { width, height },
  deviceScaleFactor: 1,
  colorScheme: args.theme === 'dark' ? 'dark' : 'light',
})

// Animations make screenshots depend on frame timing: the engine dot's pulse
// ring would differ between two captures of identical markup.
await context.addInitScript(() => {
  const style = document.createElement('style')
  style.textContent =
    '*,*::before,*::after{animation:none!important;transition:none!important;caret-color:transparent!important}'
  document.addEventListener('DOMContentLoaded', () => document.head.appendChild(style))
})

if (api) {
  await context.addInitScript(`
    (() => {
      const Native = window.WebSocket
      const Rewrite = function (url, protocols) {
        const target = String(url).replace(/^wss?:\\/\\/[^/]+/, ${JSON.stringify(api.replace(/^http/, 'ws'))})
        return protocols === undefined ? new Native(target) : new Native(target, protocols)
      }
      Rewrite.prototype = Native.prototype
      for (const key of ['CONNECTING', 'OPEN', 'CLOSING', 'CLOSED']) Rewrite[key] = Native[key]
      window.WebSocket = Rewrite
    })()
  `)
  await context.route('**/*', async (route) => {
    const url = new URL(route.request().url())
    if (url.pathname.startsWith('/rpc/') || url.pathname.startsWith('/api/')) {
      try {
        const response = await route.fetch({
          url: api + url.pathname + url.search,
          headers: { ...route.request().headers(), host: new URL(api).host },
        })
        await route.fulfill({ response })
      } catch (error) {
        await route.fulfill({ status: 502, body: String(error) })
      }
      return
    }
    await route.continue()
  })
}

const page = await context.newPage()
const errors = []
page.on('pageerror', (error) => errors.push(String(error).slice(0, 200)))

for (const route of routes) {
  await page.goto(base + route, { waitUntil: 'networkidle' }).catch(() => {})
  await page.waitForTimeout(1200)
  const name =
    route === '/' || route === '/next'
      ? 'root'
      : route.replace(/[^a-z0-9]+/gi, '_').replace(/^_|_$/g, '')
  await page.screenshot({ path: `${out}/${name}.png` })
  const markup = await page.evaluate(() => document.getElementById('root')?.outerHTML ?? '')
  writeFileSync(`${out}/${name}.html`, markup)
  console.log(`${route} -> ${name}.png (${markup.length} bytes of markup)`)
}
if (errors.length) console.log('page errors:', [...new Set(errors)].slice(0, 4))

await browser.close()
