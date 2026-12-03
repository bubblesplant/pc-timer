import type { Point, Rect } from '../toolbox/toolboxApi'

export interface Size {
  width: number
  height: number
}

export function clamp(value: number, minimum: number, maximum: number) {
  return Math.max(minimum, Math.min(value, maximum))
}

export function rectBetween(start: Point, end: Point): Rect {
  return {
    x: Math.min(start.x, end.x),
    y: Math.min(start.y, end.y),
    width: Math.abs(end.x - start.x),
    height: Math.abs(end.y - start.y),
  }
}

export function clientToImage(client: Point, bounds: Rect, image: Size): Point {
  return {
    x: Math.round(clamp((client.x - bounds.x) / bounds.width, 0, 1) * image.width),
    y: Math.round(clamp((client.y - bounds.y) / bounds.height, 0, 1) * image.height),
  }
}

export function clientToScreen(client: Point, host: Rect, viewport: Size): Point {
  const relative = clientToImage(client, { x: 0, y: 0, ...viewport }, host)
  return { x: host.x + relative.x, y: host.y + relative.y }
}

export function screenToClient(rect: Rect, host: Rect, viewport: Size): Rect {
  const scaleX = viewport.width / host.width
  const scaleY = viewport.height / host.height
  return {
    x: (rect.x - host.x) * scaleX,
    y: (rect.y - host.y) * scaleY,
    width: rect.width * scaleX,
    height: rect.height * scaleY,
  }
}

export function fitCaptureImage(
  image: Size,
  selection: Rect,
  workArea: Rect,
  naturalScale: number,
) {
  const gap = 8
  const toolbarRoom = Math.min(88, workArea.height / 4)
  const scale = Math.min(
    naturalScale,
    Math.max(1, workArea.width - gap * 2) / image.width,
    Math.max(1, workArea.height - gap * 2 - toolbarRoom) / image.height,
  )
  const width = image.width * scale
  const height = image.height * scale
  return {
    x: clamp(
      selection.x + (selection.width - width) / 2,
      workArea.x + gap,
      workArea.x + workArea.width - width - gap,
    ),
    y: clamp(
      selection.y,
      workArea.y + gap,
      workArea.y + workArea.height - height - gap - toolbarRoom,
    ),
    width,
    height,
  }
}

export function positionToolbar(selection: Rect, workArea: Rect, toolbar: Size): Point {
  const gap = 8
  const below = selection.y + selection.height + gap
  const above = selection.y - toolbar.height - gap
  const bottom = workArea.y + workArea.height - toolbar.height - gap
  return {
    x: clamp(
      selection.x + (selection.width - toolbar.width) / 2,
      workArea.x + gap,
      workArea.x + workArea.width - toolbar.width - gap,
    ),
    y: clamp(below <= bottom ? below : above, workArea.y + gap, bottom),
  }
}
