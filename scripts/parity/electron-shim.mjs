// Electron stand-in for the parity run.
//
// `src/main/platform/tray-icon.ts` and `tray-speedometer.ts` only *use* Electron
// inside their render functions; the two pure functions the harness diffs
// (`formatSpeed`, `buildSpeedometerSvg`) never touch it. tsx cannot import the
// real `electron` package outside the Electron runtime, so `electron-loader.mjs`
// resolves the specifier here instead.

export const nativeTheme = {
  shouldUseDarkColors: false,
  on() {},
  off() {},
}

export const nativeImage = {
  createFromPath() {
    return { setTemplateImage() {}, isEmpty: () => true }
  },
}

export const app = {
  dock: { hide() {}, show() {} },
  getPath: () => '/tmp',
}

export const systemPreferences = {
  getUserDefault: () => null,
  setUserDefault() {},
}

export class Tray {
  on() {}
  setToolTip() {}
  setContextMenu() {}
  setImage() {}
  popUpContextMenu() {}
  setIgnoreDoubleClickEvents() {}
  removeAllListeners() {}
  destroy() {}
}

export class Menu {}

export default { nativeTheme, nativeImage, app, systemPreferences, Tray, Menu }
