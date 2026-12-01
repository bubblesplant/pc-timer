export const buttons = {
  left: '左键',
  middle: '中键',
  right: '右键',
} as const

export const shortcutModifiers: readonly string[] = [
  'Ctrl',
  'Alt',
  'Shift',
  'Ctrl+Alt',
  'Ctrl+Shift',
  'Alt+Shift',
  'Ctrl+Alt+Shift',
]
export const shortcutKeys = [
  ...Array.from({ length: 11 }, (_, index) => `F${index + 1}`),
  ...'ABCDEFGHIJKLMNOPQRSTUVWXYZ',
  ...'0123456789',
]

export type ClickButton = keyof typeof buttons

export interface AutoClickerSettings {
  button: ClickButton
  intervalMs: number
  shortcut: string
}

export interface AutoClickerDraft {
  button: ClickButton
  interval: string
  modifiers: string
  key: string
}

export interface AutoClickerState {
  revision: number
  settings: AutoClickerSettings
  running: boolean
  shortcutRegistered: boolean
  error: string | null
}

export const defaultSettings: AutoClickerSettings = {
  button: 'left',
  intervalMs: 500,
  shortcut: 'Ctrl+Alt+F8',
}

export const minimumInterval = 50
export const maximumInterval = 60_000

export function makeDraft(settings: AutoClickerSettings): AutoClickerDraft {
  const boundary = settings.shortcut.lastIndexOf('+')
  return {
    button: settings.button,
    interval: String(settings.intervalMs),
    modifiers: boundary < 0 ? '' : settings.shortcut.slice(0, boundary),
    key: settings.shortcut.slice(boundary + 1),
  }
}

export function parseInterval(value: string) {
  const text = value.trim()
  const interval = Number(text)
  return /^\d+$/.test(text) && interval >= minimumInterval && interval <= maximumInterval
    ? interval
    : null
}

export function parseDraft(draft: AutoClickerDraft): AutoClickerSettings | null {
  const intervalMs = parseInterval(draft.interval)
  const validShortcut = draft.modifiers
    ? shortcutModifiers.includes(draft.modifiers) && shortcutKeys.includes(draft.key)
    : /^F(?:[1-9]|1[01])$/.test(draft.key)
  if (intervalMs === null || !validShortcut) {
    return null
  }

  return {
    button: draft.button,
    intervalMs,
    shortcut: draft.modifiers ? `${draft.modifiers}+${draft.key}` : draft.key,
  }
}

export function sameSettings(first: AutoClickerSettings, second: AutoClickerSettings | null) {
  return (
    first.button === second?.button &&
    first.intervalMs === second.intervalMs &&
    first.shortcut === second.shortcut
  )
}
