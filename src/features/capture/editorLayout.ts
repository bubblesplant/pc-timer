import type { Point, Rect } from '../toolbox/toolboxApi'
import type { Size } from './geometry'
import { clamp } from './geometry'

const gap = 8

function safeNumber(value: number) {
  return Math.abs(value) <= Number.MAX_SAFE_INTEGER ? value : 0
}

function safeRect(rect: Rect): Rect {
  return {
    x: safeNumber(rect.x),
    y: safeNumber(rect.y),
    width: Math.max(0, safeNumber(rect.width)),
    height: Math.max(0, safeNumber(rect.height)),
  }
}

function inset(rect: Rect): Rect {
  const insetX = Math.min(gap, rect.width / 2)
  const insetY = Math.min(gap, rect.height / 2)
  return {
    x: rect.x + insetX,
    y: rect.y + insetY,
    width: rect.width - 2 * insetX,
    height: rect.height - 2 * insetY,
  }
}

function fitImage(anchor: Rect, area: Rect): Rect {
  const scale = Math.min(
    1,
    anchor.width ? area.width / anchor.width : 1,
    anchor.height ? area.height / anchor.height : 1,
  )
  const width = anchor.width * scale
  const height = anchor.height * scale
  return {
    x: clamp(anchor.x + (anchor.width - width) / 2, area.x, area.x + area.width - width),
    y: clamp(anchor.y + (anchor.height - height) / 2, area.y, area.y + area.height - height),
    width,
    height,
  }
}

export function fitEditorLayout(
  anchor: Rect,
  workArea: Rect,
  toolbarSize: Size,
  preserveAnchor = false,
): { image: Rect; toolbar: Point } {
  const original = safeRect(anchor)
  const area = inset(safeRect(workArea))
  const image = preserveAnchor ? original : fitImage(original, area)
  const width = clamp(safeNumber(toolbarSize.width), 0, area.width)
  const height = clamp(safeNumber(toolbarSize.height), 0, area.height)
  const maxX = area.x + area.width - width
  const maxY = area.y + area.height - height
  const alignX = (rect: Rect) => clamp(rect.x + (rect.width - width) / 2, area.x, maxX)
  const centeredX = alignX(image)
  const below = image.y + image.height + gap
  if (!width || !height) return { image, toolbar: { x: centeredX, y: clamp(below, area.y, maxY) } }
  if (below <= maxY) return { image, toolbar: { x: centeredX, y: Math.max(area.y, below) } }

  const above = image.y - height - gap
  if (above >= area.y) return { image, toolbar: { x: centeredX, y: Math.min(maxY, above) } }

  const centeredY = clamp(image.y + (image.height - height) / 2, area.y, maxY)
  const right = image.x + image.width + gap
  if (right <= maxX) return { image, toolbar: { x: Math.max(area.x, right), y: centeredY } }

  const left = image.x - width - gap
  if (left >= area.x) return { image, toolbar: { x: Math.min(maxX, left), y: centeredY } }

  const dockedImage = preserveAnchor
    ? image
    : fitImage(original, { ...area, height: Math.max(0, maxY - area.y - gap) })
  return { image: dockedImage, toolbar: { x: alignX(dockedImage), y: maxY } }
}
