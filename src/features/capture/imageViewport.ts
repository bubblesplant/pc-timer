import type { Point, Rect } from '../toolbox/toolboxApi'
import type { Size } from './geometry'
import { clamp } from './geometry'

const zoomPerStep = 1.25
const minScale = 0.25
const visibleEdge = 48

export function maxImageViewportScale(initial: Rect, image: Size): number {
  if (initial.width <= 0 || initial.height <= 0) return 2
  return 2 * Math.max(1, image.width / initial.width, image.height / initial.height)
}

function panAxis(position: number, size: number, viewportStart: number, viewportSize: number) {
  const visible = Math.min(size, viewportSize, visibleEdge)
  return clamp(position, viewportStart + visible - size, viewportStart + viewportSize - visible)
}

export function panImageViewport(current: Rect, viewport: Rect, delta: Point): Rect {
  return {
    ...current,
    x: panAxis(current.x + delta.x, current.width, viewport.x, viewport.width),
    y: panAxis(current.y + delta.y, current.height, viewport.y, viewport.height),
  }
}

export function zoomImageViewport(
  initial: Rect,
  current: Rect,
  viewport: Rect,
  pointer: Point,
  wheelSteps: number,
  maxScale: number,
): Rect {
  if (
    !wheelSteps ||
    initial.width <= 0 ||
    initial.height <= 0 ||
    current.width <= 0 ||
    current.height <= 0
  )
    return current

  const currentScale = current.width / initial.width
  const scale = clamp(currentScale * zoomPerStep ** wheelSteps, minScale, Math.max(1, maxScale))
  if (Math.abs(scale - currentScale) < Number.EPSILON) return current

  const ratio = scale / currentScale
  const offsetX = clamp(pointer.x - current.x, 0, current.width)
  const offsetY = clamp(pointer.y - current.y, 0, current.height)
  const next = {
    x: current.x + offsetX * (1 - ratio),
    y: current.y + offsetY * (1 - ratio),
    width: initial.width * scale,
    height: initial.height * scale,
  }
  return panImageViewport(next, viewport, { x: 0, y: 0 })
}

export function clipImageViewport(image: Rect, viewport: Rect): Rect {
  const x = Math.max(image.x, viewport.x)
  const y = Math.max(image.y, viewport.y)
  return {
    x,
    y,
    width: Math.max(0, Math.min(image.x + image.width, viewport.x + viewport.width) - x),
    height: Math.max(0, Math.min(image.y + image.height, viewport.y + viewport.height) - y),
  }
}
