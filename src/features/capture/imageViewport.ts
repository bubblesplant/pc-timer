import type { Point, Rect } from '../toolbox/toolboxApi'
import type { Size } from './geometry'
import { clamp } from './geometry'

const zoomPerStep = 1.25

export function maxImageViewportScale(initial: Rect, image: Size): number {
  if (initial.width <= 0 || initial.height <= 0) return 2
  return 2 * Math.max(1, image.width / initial.width, image.height / initial.height)
}

function panAxis(position: number, size: number, viewportStart: number, viewportSize: number) {
  const opposite = viewportStart + viewportSize - size
  return clamp(position, Math.min(viewportStart, opposite), Math.max(viewportStart, opposite))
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
  const scale = clamp(currentScale * zoomPerStep ** wheelSteps, 1, Math.max(1, maxScale))
  if (scale <= 1 + Number.EPSILON) return initial
  if (scale === currentScale) return current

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

export function imageViewportBounds(workArea: Rect, toolbar?: Rect): Rect {
  const bottom = workArea.y + workArea.height
  if (
    !toolbar?.width ||
    !toolbar.height ||
    toolbar.x >= workArea.x + workArea.width ||
    toolbar.x + toolbar.width <= workArea.x ||
    toolbar.y >= bottom ||
    toolbar.y + toolbar.height <= workArea.y
  )
    return workArea

  const gap = 8
  const upperHeight = Math.max(0, toolbar.y - gap - workArea.y)
  const lowerY = Math.min(bottom, toolbar.y + toolbar.height + gap)
  const lowerHeight = bottom - lowerY
  if (upperHeight >= lowerHeight && upperHeight > 0) return { ...workArea, height: upperHeight }
  if (lowerHeight > 0) return { ...workArea, y: lowerY, height: lowerHeight }
  return workArea
}
