import type { MonitorSnapshot, Point, Rect } from '../toolbox/toolboxApi'
import { rectBetween } from './geometry'

export interface DragSample {
  start: Point
  point: Point
  dragged: boolean
}

const edgeDistance = 6

function contains(rect: Rect, point: Point) {
  return (
    point.x >= rect.x &&
    point.x < rect.x + rect.width &&
    point.y >= rect.y &&
    point.y < rect.y + rect.height
  )
}

export function windowAt(point: Point, windows: readonly Rect[]) {
  return windows.find((bounds) => contains(bounds, point))
}

function nearestEdge(value: number, first: number, last: number, distance: number) {
  const edge = Math.abs(value - first) <= Math.abs(value - last) ? first : last
  return Math.abs(value - edge) <= distance ? edge : undefined
}

function edgesNear(point: Point, bounds: Rect, distance: number) {
  const right = bounds.x + bounds.width
  const bottom = bounds.y + bounds.height
  if (
    point.x < bounds.x - distance ||
    point.x > right + distance ||
    point.y < bounds.y - distance ||
    point.y > bottom + distance
  )
    return

  const x = nearestEdge(point.x, bounds.x, right, distance)
  const y = nearestEdge(point.y, bounds.y, bottom, distance)
  if (x !== undefined || y !== undefined) return { bounds, x, y }
}

function snapEdges(point: Point, windows: readonly Rect[], monitors: readonly MonitorSnapshot[]) {
  const monitor = monitors.find(({ boundsPx }) => contains(boundsPx, point))
  const distance = edgeDistance * (monitor?.scaleFactor ?? 1)
  for (const bounds of windows) {
    const edges = edgesNear(point, bounds, distance)
    if (edges) return edges
    if (contains(bounds, point)) break
  }
  if (monitor) return edgesNear(point, monitor.boundsPx, distance)
}

export function snapCaptureDrag(
  { start, point, dragged }: DragSample,
  windows: readonly Rect[],
  monitors: readonly MonitorSnapshot[],
) {
  const matchingWindow = dragged ? undefined : windowAt(start, windows)
  if (matchingWindow) return { rect: matchingWindow, guides: [] }

  const edges = dragged ? snapEdges(point, windows, monitors) : undefined
  if (!edges) return { rect: rectBetween(start, point), guides: [] }

  const { bounds } = edges
  const guides: Rect[] = []
  const snapped = { ...point }
  if (edges.x !== undefined && edges.x !== start.x) {
    snapped.x = edges.x
    guides.push({ x: edges.x, y: bounds.y, width: 0, height: bounds.height })
  }
  if (edges.y !== undefined && edges.y !== start.y) {
    snapped.y = edges.y
    guides.push({ x: bounds.x, y: edges.y, width: bounds.width, height: 0 })
  }
  return { rect: rectBetween(start, snapped), guides }
}
