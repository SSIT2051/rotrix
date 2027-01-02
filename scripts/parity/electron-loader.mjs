// Resolve `electron` to the parity stand-in: the harness only runs Motrix's
// pure tray helpers, which take Electron as a runtime dependency they never
// call outside the render functions.
import { pathToFileURL } from 'node:url'
import path from 'node:path'

const shim = pathToFileURL(
  path.join(path.dirname(new URL(import.meta.url).pathname), 'electron-shim.mjs')
).href

export async function resolve(specifier, context, next) {
  if (specifier === 'electron') {
    return { url: shim, shortCircuit: true }
  }
  return next(specifier, context)
}
