import type { OcrResult, OcrWord } from '../toolbox/toolboxApi'

export interface OcrTextRange {
  start: number
  end: number
}

type WordRange = OcrWord & OcrTextRange

export type OcrDocument = ReturnType<typeof ocrDocument>

export function ocrDocument(result: OcrResult) {
  let text = ''
  const words: WordRange[] = []
  for (const block of result.blocks) {
    if (text) text += '\n\n'
    const offset = text.length
    let cursor = 0
    for (const word of block.words) {
      if (!word.text) continue
      const position = block.text.indexOf(word.text, cursor)
      if (position < 0) continue
      cursor = position + word.text.length
      words.push({ ...word, start: offset + position, end: offset + cursor })
    }
    text += block.text
  }
  return { text, words }
}

export function selectedWords(original: OcrDocument, edited: string, start: number, end: number) {
  if (start === end) return []
  const length = Math.min(original.text.length, edited.length)
  let prefix = 0
  while (prefix < length && original.text[prefix] === edited[prefix]) prefix++
  let suffix = 0
  while (
    suffix < length - prefix &&
    original.text[original.text.length - suffix - 1] === edited[edited.length - suffix - 1]
  )
    suffix++
  const displacement = edited.length - original.text.length
  return original.words.filter((word) => {
    if (word.end <= prefix) return word.start < end && word.end > start
    if (word.start >= original.text.length - suffix) {
      return word.start + displacement < end && word.end + displacement > start
    }
    return false
  })
}
