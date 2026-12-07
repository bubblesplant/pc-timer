import type { Point, Rect } from '../toolbox/toolboxApi'
import type { OcrDocument, OcrTextRange } from './ocrWords'

type Word = OcrDocument['words'][number]

interface TextCaret {
  readonly offset: number
  readonly x: number
}

interface LayoutWord extends Readonly<OcrTextRange> {
  readonly rect: Readonly<Rect>
  readonly carets: readonly TextCaret[]
}

interface TextLine {
  readonly rect: Readonly<Rect>
  readonly words: readonly LayoutWord[]
}

type PinTextLayout = readonly TextLine[]

const segmenter =
  typeof Intl.Segmenter === 'function'
    ? new Intl.Segmenter(undefined, { granularity: 'grapheme' })
    : null
const wideGrapheme = /[\p{Script=Han}\u3000-\u303f\uff01-\uff60\p{Extended_Pictographic}]/u

function layoutWord(word: Word): LayoutWord {
  const segments = segmenter
    ? Array.from(segmenter.segment(word.text), ({ segment }) => segment)
    : Array.from(word.text)
  const widths = segments.map((segment) => (wideGrapheme.test(segment) ? 2 : 1))
  const totalWidth = widths.reduce((sum, width) => sum + width, 0)
  let offset = word.start
  let advance = 0
  const carets = segments.map((segment, index) => {
    const caret = { offset, x: word.rect.x + (advance / totalWidth) * word.rect.width }
    offset += segment.length
    advance += widths[index]!
    return caret
  })
  carets.push({ offset: word.end, x: word.rect.x + word.rect.width })
  return { start: word.start, end: word.end, rect: { ...word.rect }, carets }
}

function mergeRects(first: Rect, second: Rect): Rect {
  const left = Math.min(first.x, second.x)
  const top = Math.min(first.y, second.y)
  return {
    x: left,
    y: top,
    width: Math.max(first.x + first.width, second.x + second.width) - left,
    height: Math.max(first.y + first.height, second.y + second.height) - top,
  }
}

export function pinTextLayout(words: readonly Word[], text: string): PinTextLayout {
  const lines: TextLine[] = []
  let line: { rect: Rect; words: LayoutWord[] } | undefined
  let previousEnd = 0
  for (const word of words) {
    if (!word.text || word.rect.width <= 0 || word.rect.height <= 0) continue
    const positioned = layoutWord(word)
    if (!line || text.slice(previousEnd, word.start).includes('\n')) {
      line = { rect: { ...word.rect }, words: [positioned] }
      lines.push(line)
    } else {
      line.rect = mergeRects(line.rect, word.rect)
      line.words.push(positioned)
    }
    previousEnd = word.end
  }
  return lines
}

function distanceToAxis(value: number, start: number, length: number) {
  return Math.max(start - value, value - start - length, 0)
}

function nearestLine(layout: PinTextLayout, point: Point) {
  let nearest: TextLine | undefined
  let minVertical = Number.POSITIVE_INFINITY
  let minHorizontal = Number.POSITIVE_INFINITY
  for (const line of layout) {
    const vertical = distanceToAxis(point.y, line.rect.y, line.rect.height)
    const horizontal = distanceToAxis(point.x, line.rect.x, line.rect.width)
    if (vertical < minVertical || (vertical === minVertical && horizontal < minHorizontal)) {
      nearest = line
      minVertical = vertical
      minHorizontal = horizontal
    }
  }
  return nearest
}

function nearestWord(layout: PinTextLayout, point: Point, tolerance: number) {
  const limit = tolerance ** 2
  let minDistance = Number.POSITIVE_INFINITY
  let nearest: LayoutWord | undefined
  for (const line of layout) {
    if (distanceToAxis(point.y, line.rect.y, line.rect.height) > tolerance) continue
    for (const word of line.words) {
      const horizontal = distanceToAxis(point.x, word.rect.x, word.rect.width)
      const vertical = distanceToAxis(point.y, word.rect.y, word.rect.height)
      const distance = horizontal ** 2 + vertical ** 2
      if (distance <= limit && distance < minDistance) {
        minDistance = distance
        nearest = word
      }
    }
  }
  return nearest
}

export function pinTextCaret(
  layout: PinTextLayout,
  point: Point,
  tolerance?: number,
): number | null {
  const word = nearestWord(layout, point, tolerance ?? 0)
  const words = word ? [word] : tolerance === undefined ? nearestLine(layout, point)?.words : null
  if (!words) return null
  let nearest: number | null = null
  let minDistance = Number.POSITIVE_INFINITY
  for (const candidate of words) {
    for (const caret of candidate.carets) {
      const distance = Math.abs(point.x - caret.x)
      if (distance < minDistance) {
        minDistance = distance
        nearest = caret.offset
      }
    }
  }
  return nearest
}

function caretX(word: LayoutWord, offset: number) {
  return word.carets.find((caret) => caret.offset >= offset)?.x ?? word.rect.x + word.rect.width
}

function selectedGap(first: LayoutWord, second: LayoutWord, start: number, end: number) {
  const gapStart = Math.max(start, first.end)
  const gapEnd = Math.min(end, second.start)
  const left = first.rect.x + first.rect.width
  const width = second.rect.x - left
  if (gapStart >= gapEnd || width <= 0) return null
  const pixelsPerOffset = width / (second.start - first.end)
  return {
    left: left + (gapStart - first.end) * pixelsPerOffset,
    right: left + (gapEnd - first.end) * pixelsPerOffset,
  }
}

export function pinTextHighlights(layout: PinTextLayout, range: OcrTextRange): Rect[] {
  const start = Math.min(range.start, range.end)
  const end = Math.max(range.start, range.end)
  if (start === end) return []
  const highlights: Rect[] = []
  for (const line of layout) {
    let left = Number.POSITIVE_INFINITY
    let right = Number.NEGATIVE_INFINITY
    let previous: LayoutWord | undefined
    for (const word of line.words) {
      const gap = previous && selectedGap(previous, word, start, end)
      if (gap) {
        left = Math.min(left, gap.left)
        right = Math.max(right, gap.right)
      }
      previous = word
      if (word.end <= start || word.start >= end) continue
      left = Math.min(left, caretX(word, start))
      right = Math.max(right, caretX(word, end))
    }
    if (right > left) {
      highlights.push({ x: left, y: line.rect.y, width: right - left, height: line.rect.height })
    }
  }
  return highlights
}
