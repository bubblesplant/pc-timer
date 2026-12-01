type Keydown = Pick<
  KeyboardEvent,
  | 'key'
  | 'code'
  | 'keyCode'
  | 'ctrlKey'
  | 'altKey'
  | 'shiftKey'
  | 'metaKey'
  | 'repeat'
  | 'isComposing'
>

export function chordFromKeydown(event: Keydown): string | null {
  if (
    event.repeat ||
    event.metaKey ||
    event.isComposing ||
    event.keyCode === 229 ||
    ['Process', 'Dead', 'Unidentified'].includes(event.key) ||
    event.code.startsWith('Numpad')
  ) {
    return null
  }

  const functionKey = /^F(?:[1-9]|1[01])$/.test(event.key)
  const modifiers = `${event.ctrlKey ? 'Ctrl+' : ''}${event.altKey ? 'Alt+' : ''}${event.shiftKey ? 'Shift+' : ''}`
  if (functionKey) return modifiers === 'Alt+' && event.key === 'F4' ? null : modifiers + event.key
  if (!modifiers) return null

  const key = /^[a-z0-9]$/i.test(event.key)
    ? event.key.toUpperCase()
    : event.shiftKey
      ? /^Digit(\d)$/.exec(event.code)?.[1]
      : undefined
  return key ? modifiers + key : null
}
