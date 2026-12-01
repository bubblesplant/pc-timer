import { expect, it } from 'vite-plus/test'
import { chordFromKeydown } from './shortcutChord'

const keydown = (key: string, overrides: Partial<Parameters<typeof chordFromKeydown>[0]> = {}) => ({
  key,
  code: '',
  keyCode: 0,
  ctrlKey: false,
  altKey: false,
  shiftKey: false,
  metaKey: false,
  repeat: false,
  isComposing: false,
  ...overrides,
})

it.each(['F1', 'F8', 'F11'])('accepts the bare function key %s', (key) => {
  expect(chordFromKeydown(keydown(key, { code: key }))).toBe(key)
})

it('normalizes modifier order, letter case and shifted digit keys', () => {
  expect(chordFromKeydown(keydown('Z', { ctrlKey: true, altKey: true, shiftKey: true }))).toBe(
    'Ctrl+Alt+Shift+Z',
  )
  expect(chordFromKeydown(keydown('a', { ctrlKey: true }))).toBe('Ctrl+A')
  expect(chordFromKeydown(keydown('2', { altKey: true, code: 'Digit2' }))).toBe('Alt+2')
  expect(chordFromKeydown(keydown('!', { shiftKey: true, code: 'Digit1' }))).toBe('Shift+1')
  expect(chordFromKeydown(keydown(')', { ctrlKey: true, shiftKey: true, code: 'Digit0' }))).toBe(
    'Ctrl+Shift+0',
  )
  expect(chordFromKeydown(keydown('F4', { ctrlKey: true, altKey: true }))).toBe('Ctrl+Alt+F4')
})

it.each([
  keydown('f'),
  keydown('1', { code: 'Digit1' }),
  keydown('F12', { ctrlKey: true }),
  keydown('AudioVolumeMute', { code: 'F8' }),
  keydown('Shift', { shiftKey: true }),
  keydown('F4', { altKey: true }),
  keydown('F8', { metaKey: true }),
  keydown('F8', { repeat: true }),
  keydown('F8', { isComposing: true }),
  keydown('F8', { keyCode: 229 }),
  keydown('Process', { shiftKey: true, code: 'Digit1' }),
  keydown('Dead', { shiftKey: true, code: 'Digit1' }),
  keydown('1', { ctrlKey: true, code: 'Numpad1' }),
  keydown('!', { shiftKey: true, code: 'IntlBackslash' }),
])('rejects unsupported keydown events: $key ($code)', (event) => {
  expect(chordFromKeydown(event)).toBeNull()
})
