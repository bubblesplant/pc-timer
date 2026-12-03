import type { Annotation, Point, Rect } from '../toolbox/toolboxApi'
import type { Size } from './geometry'
import { clamp } from './geometry'

export function textAnnotationOrigin(point: Point, image: Size, fontSize: number): Point {
  return {
    x: clamp(point.x, 0, Math.max(0, image.width - fontSize)),
    y: clamp(point.y, 0, Math.max(0, image.height - fontSize * 2)),
  }
}

function pointBounds(points: Point[], padding: number): Rect {
  const xs = points.map((point) => point.x)
  const ys = points.map((point) => point.y)
  const x = Math.min(...xs) - padding
  const y = Math.min(...ys) - padding
  return { x, y, width: Math.max(...xs) + padding - x, height: Math.max(...ys) + padding - y }
}

export function annotationBounds(mark: Annotation): Rect {
  if (mark.kind === 'mosaic' || mark.kind === 'rectangle') return mark.bounds
  if (mark.kind === 'arrow') return pointBounds([mark.start, mark.end], 4)
  if (mark.kind === 'pen' || mark.kind === 'mosaicBrush') return pointBounds(mark.points, 4)
  const lines = mark.text.split('\n')
  const widest = Math.max(
    1,
    ...lines.map((line) =>
      [...line].reduce((width, glyph) => width + (glyph.charCodeAt(0) < 128 ? 0.62 : 1), 0),
    ),
  )
  return {
    ...mark.position,
    width: mark.fontSizePx * widest,
    height: mark.fontSizePx * (2 * (lines.length - 1) + 1.4),
  }
}

function isNearSegment(point: Point, start: Point, end: Point, tolerance: number) {
  const dx = end.x - start.x
  const dy = end.y - start.y
  const lengthSquared = dx * dx + dy * dy
  const along = lengthSquared
    ? clamp(((point.x - start.x) * dx + (point.y - start.y) * dy) / lengthSquared, 0, 1)
    : 0
  return Math.hypot(point.x - start.x - along * dx, point.y - start.y - along * dy) <= tolerance
}

export function hitAnnotation(mark: Annotation, point: Point, tolerance: number) {
  if (mark.kind === 'arrow') {
    const path = arrowPreview(mark.start, mark.end, mark.stroke.widthPx)
    return path.some((end, index) =>
      isNearSegment(point, path[index - 1] ?? end, end, tolerance + mark.stroke.widthPx / 2),
    )
  }
  if (mark.kind === 'pen' || mark.kind === 'mosaicBrush') {
    const radius = (mark.kind === 'pen' ? mark.stroke.widthPx : mark.widthPx) / 2
    return mark.points.some((end, index) =>
      isNearSegment(point, mark.points[index - 1] ?? end, end, tolerance + radius),
    )
  }
  const { x, y, width, height } = annotationBounds(mark)
  const margin = tolerance + (mark.kind === 'rectangle' ? mark.stroke.widthPx / 2 : 0)
  return (
    point.x >= x - margin &&
    point.x <= x + width + margin &&
    point.y >= y - margin &&
    point.y <= y + height + margin &&
    (mark.kind !== 'rectangle' ||
      Math.min(point.x - x, x + width - point.x, point.y - y, y + height - point.y) <= margin)
  )
}

export function arrowPreview(start: Point, end: Point, width: number) {
  const deltaX = end.x - start.x
  const deltaY = end.y - start.y
  const length = Math.hypot(deltaX, deltaY)
  if (!length) return [start, end]
  const head = Math.min(length * 0.24, Math.max(width * 3.5, 9))
  const headX = (head * deltaX) / length
  const headY = (head * deltaY) / length
  const roundPixel = (coordinate: number) =>
    Math.sign(coordinate) * Math.round(Math.abs(coordinate))
  const wing = (side: number) => ({
    x: roundPixel(end.x - headX + side * headY * 0.55),
    y: roundPixel(end.y - headY - side * headX * 0.55),
  })
  return [start, end, wing(1), end, wing(-1)]
}
