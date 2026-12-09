import type { Point, Rect } from '../toolbox/toolboxApi'
import type { Alignment, Axis, CollageItemSize, FreePlacements } from './layout'
import { boundsOf } from './layout'

export type ResizeHandle = 'n' | 'ne' | 'e' | 'se' | 's' | 'sw' | 'w' | 'nw'

export function gridPlacements(items: CollageItemSize[], existing: FreePlacements, gap: number) {
  const columns = Math.max(1, Math.ceil(Math.sqrt(items.length)))
  const widths: number[] = []
  const heights: number[] = []
  const sizes = items.map((item, index) => {
    const col = index % columns
    const row = Math.floor(index / columns)
    const width = existing[item.id]?.width ?? item.widthPx
    const height = existing[item.id]?.height ?? item.heightPx
    widths[col] = Math.max(widths[col] ?? 0, width)
    heights[row] = Math.max(heights[row] ?? 0, height)
    return { id: item.id, col, row, width, height }
  })
  const offsets = (lengths: number[]) =>
    lengths.reduce<number[]>(
      (positions, length) => {
        positions.push(positions[positions.length - 1] + length + gap)
        return positions
      },
      [0],
    )
  const xs = offsets(widths)
  const ys = offsets(heights)
  return Object.fromEntries(
    sizes.map(({ id, col, row, width, height }) => [
      id,
      {
        x: xs[col] + (widths[col] - width) / 2,
        y: ys[row] + (heights[row] - height) / 2,
        width,
        height,
      },
    ]),
  )
}

export function alignPlacements(
  placements: FreePlacements,
  ids: string[],
  axis: Axis,
  alignment: Alignment,
): FreePlacements {
  if (ids.length < 2) return placements
  const bounds = boundsOf(ids.map((id) => placements[id]))
  const dimension = axis === 'x' ? 'width' : 'height'
  const fraction = alignment === 'start' ? 0 : alignment === 'center' ? 0.5 : 1
  const next = { ...placements }
  for (const id of ids) {
    const rect = placements[id]
    next[id] = { ...rect, [axis]: bounds[axis] + (bounds[dimension] - rect[dimension]) * fraction }
  }
  return next
}

export function distributePlacements(placements: FreePlacements, ids: string[], axis: Axis) {
  if (ids.length < 3) return placements
  const dimension = axis === 'x' ? 'width' : 'height'
  const sorted = [...ids].sort((a, b) => placements[a][axis] - placements[b][axis])
  const first = placements[sorted[0]]
  const last = placements[sorted[sorted.length - 1]]
  const sizes = sorted.reduce((sum, id) => sum + placements[id][dimension], 0)
  const gap = (last[axis] + last[dimension] - first[axis] - sizes) / (sorted.length - 1)
  const next = { ...placements }
  let position = first[axis]
  for (const id of sorted) {
    next[id] = { ...placements[id], [axis]: position }
    position += placements[id][dimension] + gap
  }
  return next
}

export function resizePlacement(rect: Rect, handle: ResizeHandle, dx: number, dy: number): Rect {
  const horizontal = handle.includes('w') ? -1 : handle.includes('e') ? 1 : 0
  const vertical = handle.includes('n') ? -1 : handle.includes('s') ? 1 : 0
  const vectorX = rect.width * horizontal
  const vectorY = rect.height * vertical
  const relative = (dx * vectorX + dy * vectorY) / (vectorX ** 2 + vectorY ** 2)
  const scale = Math.max(1 / rect.width, 1 / rect.height, 1 + relative)
  const width = rect.width * scale
  const height = rect.height * scale
  return {
    x: rect.x + ((1 - horizontal) * (rect.width - width)) / 2,
    y: rect.y + ((1 - vertical) * (rect.height - height)) / 2,
    width,
    height,
  }
}

function snapAxis(moving: [number, number], targets: [number, number][], threshold: number) {
  const [start, length] = moving
  const reference = [start, start + length / 2, start + length]
  let guide: number | null = null
  let adjustment = Infinity
  for (const [target, size] of targets) {
    for (const coordinate of [target, target + size / 2, target + size]) {
      for (const position of reference) {
        const delta = coordinate - position
        if (Math.abs(delta) <= threshold && Math.abs(delta) < Math.abs(adjustment)) {
          guide = coordinate
          adjustment = delta
        }
      }
    }
  }
  return { guide, adjustment: guide === null ? 0 : adjustment }
}

export function snapTranslation(
  moving: Rect,
  stationary: Rect[],
  movement: Point,
  threshold: number,
) {
  const x = snapAxis(
    [moving.x + movement.x, moving.width],
    stationary.map((rect) => [rect.x, rect.width]),
    threshold,
  )
  const y = snapAxis(
    [moving.y + movement.y, moving.height],
    stationary.map((rect) => [rect.y, rect.height]),
    threshold,
  )
  return {
    x: movement.x + x.adjustment,
    y: movement.y + y.adjustment,
    guides: { x: x.guide, y: y.guide },
  }
}
