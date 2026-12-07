import type { OcrWord } from '../toolbox/toolboxApi'
import { expect, it } from 'vite-plus/test'
import { ocrDocument } from './ocrWords'
import { pinTextCaret, pinTextHighlights, pinTextLayout } from './pinTextSelection'

function word(text: string, x: number, y: number, width: number): OcrWord {
  return { id: text, text, rect: { x, y, width, height: 16 } }
}

it('selects inside a word with one continuous highlight across the gap', () => {
  const { text, words } = ocrDocument({
    blocks: [
      {
        id: 'line',
        text: 'hello world',
        words: [word('hello', 20, 10, 50), word('world', 80, 10, 50)],
      },
    ],
  })
  const layout = pinTextLayout(words, text)
  const start = pinTextCaret(layout, { x: 30, y: 18 }, 8)!
  const end = pinTextCaret(layout, { x: 100, y: 18 })!

  expect(text.slice(start, end)).toBe('ello wo')
  expect(pinTextHighlights(layout, { start, end })).toEqual([
    { x: 30, y: 10, width: 70, height: 16 },
  ])
  expect(pinTextHighlights(layout, { start: 5, end: 6 })).toEqual([
    { x: 70, y: 10, width: 10, height: 16 },
  ])
  expect(pinTextCaret(layout, { x: 150, y: 18 }, 8)).toBeNull()
})

it('follows the current line and retains the line break when dragged backwards', () => {
  const { text, words } = ocrDocument({
    blocks: [
      {
        id: 'paragraph',
        text: '中文文字\n第二行',
        words: [word('中文文字', 20, 40, 80), word('第二行', 20, 70, 60)],
      },
    ],
  })
  const layout = pinTextLayout(words, text)
  const anchor = pinTextCaret(layout, { x: 60, y: 78 }, 8)!
  const focus = pinTextCaret(layout, { x: 40, y: 48 })!

  expect(text.slice(focus, anchor)).toBe('文文字\n第二')
  expect(pinTextHighlights(layout, { start: anchor, end: focus })).toEqual([
    { x: 40, y: 40, width: 60, height: 16 },
    { x: 20, y: 70, width: 40, height: 16 },
  ])
  expect(pinTextCaret(layout, { x: 220, y: 48 })).toBe(4)
})

it('chooses the correct column and never splits a joined emoji or combining character', () => {
  const { text, words } = ocrDocument({
    blocks: [
      { id: 'left', text: '左列', words: [word('左列', 20, 10, 40)] },
      { id: 'right', text: 'A\u0301👩‍💻', words: [word('A\u0301👩‍💻', 200, 10, 60)] },
    ],
  })
  const layout = pinTextLayout(words, text)
  const start = pinTextCaret(layout, { x: 201, y: 18 }, 8)!
  const inside = pinTextCaret(layout, { x: 220, y: 18 })!
  const end = pinTextCaret(layout, { x: 280, y: 18 })!

  expect(text.slice(start, inside)).toBe('A\u0301')
  expect(text.slice(inside, end)).toBe('👩‍💻')
})
