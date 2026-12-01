import type { Annotation, Point, Rect } from '../toolbox/toolboxApi'
import type { Size } from './geometry'
import { clamp } from './geometry'

function pointBounds(points: Point[], padding: number): Rect {
  const xs = points.map((point) => point.x)
  const ys = points.map((point) => point.y)
  const x = Math.min(...xs) - padding
  const y = Math.min(...ys) - padding
  return { x, y, width: Math.max(...xs) + padding - x, height: Math.max(...ys) + padding - y }
}

export function annotationBounds(mark: Annotation): Rect {
  if (mark.kind === 'mosaic' || mark.kind === 'rectangle') return mark.bounds
  if (mark.kind === 'arrow')
    return pointBounds(
      arrowPreview(mark.start, mark.end, mark.stroke.widthPx),
      mark.stroke.widthPx / 2,
    )
  if (mark.kind === 'pen') return pointBounds(mark.points, mark.stroke.widthPx / 2)
  if (mark.kind === 'mosaicBrush') return pointBounds(mark.points, mark.widthPx / 2)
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

export function wheelSizedLength(length: number, direction: number) {
  return Math.max(1, length + direction * Math.max(1, Math.round(length / 8)))
}

export function resizeAnnotationPath(points: Point[], factor: number, image: Size, origin?: Point) {
  if (points.length < 2 || factor === 1) return { points, factor: 1 }
  const bounds = pointBounds(points, 0)
  const extent = Math.max(bounds.width, bounds.height)
  if (!extent) return { points, factor: 1 }
  const anchor = origin ?? { x: bounds.x + bounds.width / 2, y: bounds.y + bounds.height / 2 }
  const limit = (center: number, low: number, high: number, size: number) =>
    Math.min(
      center > low ? center / (center - low) : Infinity,
      high > center ? (size - 1 - center) / (high - center) : Infinity,
    )
  const scale = clamp(
    factor,
    1 / extent,
    Math.min(
      limit(anchor.x, bounds.x, bounds.x + bounds.width, image.width),
      limit(anchor.y, bounds.y, bounds.y + bounds.height, image.height),
    ),
  )
  return {
    points: points.map((point) => ({
      x: Math.round(anchor.x + (point.x - anchor.x) * scale),
      y: Math.round(anchor.y + (point.y - anchor.y) * scale),
    })),
    factor: scale,
  }
}

export function resizeArrowEnd(start: Point, end: Point, offset: number, image: Size): Point {
  const dx = end.x - start.x
  const dy = end.y - start.y
  const length = Math.hypot(dx, dy)
  if (!length || !offset) return end
  const limit = (origin: number, delta: number, size: number) =>
    delta > 0 ? (size - 1 - origin) / delta : delta < 0 ? -origin / delta : Infinity
  const scale = Math.min(
    Math.max(1, length + offset) / length,
    limit(start.x, dx, image.width),
    limit(start.y, dy, image.height),
  )
  return { x: Math.round(start.x + dx * scale), y: Math.round(start.y + dy * scale) }
}

export function arrowPreview(start: Point, end: Point, width: number) {
  const deltaX = end.x - start.x
  const deltaY = end.y - start.y
  const length = Math.hypot(deltaX, deltaY)
  if (!length) return [start, end]
  const head = Math.min(length * 0.24, Math.max(width * 3.5, 9))
  const headX = (head * deltaX) / length
  const headY = (head * deltaY) / length
  const wing = (side: number) => ({
    x: end.x - headX + side * headY * 0.55,
    y: end.y - headY - side * headX * 0.55,
  })
  return [start, end, wing(1), end, wing(-1)]
}

export function resizeAnnotationBounds(bounds: Rect, direction: number, image: Size): Rect {
  const width = Math.min(image.width, wheelSizedLength(bounds.width, direction))
  const height = Math.min(image.height, wheelSizedLength(bounds.height, direction))
  return {
    x: clamp(Math.round(bounds.x + (bounds.width - width) / 2), 0, image.width - width),
    y: clamp(Math.round(bounds.y + (bounds.height - height) / 2), 0, image.height - height),
    width,
    height,
  }
}
