import type { Point, Rect } from '../toolbox/toolboxApi'

export type CollageMode = 'vertical' | 'horizontal' | 'free'
export type Alignment = 'start' | 'center' | 'end'
export type Axis = 'x' | 'y'
export type Insets = Record<'top' | 'right' | 'bottom' | 'left', number>
export type FreePlacements = Record<string, Rect>

export interface CollageItemSize {
  id: string
  widthPx: number
  heightPx: number
}

export interface LayoutSettings {
  mode: CollageMode
  alignment: Alignment
  gap: number
  individualGaps: Record<string, number> | null
  padding: Insets
  fixedWidth: number | null
  fixedHeight: number | null
  free: FreePlacements
}

export interface LayoutLayer {
  id: string
  rect: Rect
}

export interface LayoutGap {
  key: string
  pixels: number
  rect: Rect
}

export interface LayoutGeometry {
  width: number
  height: number
  layers: LayoutLayer[]
  gaps: LayoutGap[]
  scale: number
  translation: Point
  issue: 'too-small' | 'too-large' | null
}

export const MAX_COLLAGE_EDGE = 16_384
export const MAX_COLLAGE_PIXELS = 20_000_000

export function gapKey(before: string, after: string) {
  return JSON.stringify([before, after])
}

export function boundsOf(rectangles: Rect[]): Rect {
  let left = Infinity
  let top = Infinity
  let right = -Infinity
  let bottom = -Infinity
  for (const rect of rectangles) {
    left = Math.min(left, rect.x)
    top = Math.min(top, rect.y)
    right = Math.max(right, rect.x + rect.width)
    bottom = Math.max(bottom, rect.y + rect.height)
  }
  return rectangles.length
    ? { x: left, y: top, width: right - left, height: bottom - top }
    : { x: 0, y: 0, width: 0, height: 0 }
}

function scaleToFit(
  width: number,
  height: number,
  extraWidth: number,
  extraHeight: number,
  settings: LayoutSettings,
) {
  const widthScale =
    settings.fixedWidth === null ? Infinity : (settings.fixedWidth - extraWidth) / width
  const heightScale =
    settings.fixedHeight === null ? Infinity : (settings.fixedHeight - extraHeight) / height
  const scale = Math.min(widthScale, heightScale)
  return scale === Infinity ? 1 : Math.max(0, scale)
}

function alignOffset(freeSpace: number, alignment: Alignment) {
  if (alignment === 'end') return freeSpace
  if (alignment === 'center') return freeSpace / 2
  return 0
}

function layoutIssue(
  width: number,
  height: number,
  layers: LayoutLayer[],
): LayoutGeometry['issue'] {
  if (
    width > MAX_COLLAGE_EDGE ||
    height > MAX_COLLAGE_EDGE ||
    width * height > MAX_COLLAGE_PIXELS
  ) {
    return 'too-large'
  }
  if (
    layers.some(
      ({ rect }) =>
        rect.width < 1 ||
        rect.height < 1 ||
        rect.x < 0 ||
        rect.y < 0 ||
        rect.x + rect.width > width ||
        rect.y + rect.height > height,
    )
  )
    return 'too-small'
  return null
}

export function projectPlacement(
  rect: Rect,
  { scale, translation }: Pick<LayoutGeometry, 'scale' | 'translation'>,
): Rect {
  const left = Math.round(rect.x * scale + translation.x)
  const top = Math.round(rect.y * scale + translation.y)
  return {
    x: left,
    y: top,
    width: Math.round((rect.x + rect.width) * scale + translation.x) - left,
    height: Math.round((rect.y + rect.height) * scale + translation.y) - top,
  }
}

export function calculateLayout(
  items: CollageItemSize[],
  settings: LayoutSettings,
): LayoutGeometry {
  const { padding } = settings
  const paddingWidth = padding.left + padding.right
  const paddingHeight = padding.top + padding.bottom
  if (!items.length) {
    return {
      width: settings.fixedWidth ?? Math.max(1, paddingWidth),
      height: settings.fixedHeight ?? Math.max(1, paddingHeight),
      layers: [],
      gaps: [],
      scale: 1,
      translation: { x: padding.left, y: padding.top },
      issue: null,
    }
  }

  if (settings.mode === 'free') {
    const placements = items.map((item) => ({
      id: item.id,
      rect: settings.free[item.id] ?? { x: 0, y: 0, width: item.widthPx, height: item.heightPx },
    }))
    const bounds = boundsOf(placements.map(({ rect }) => rect))
    const scale = scaleToFit(bounds.width, bounds.height, paddingWidth, paddingHeight, settings)
    const width =
      settings.fixedWidth ?? Math.max(1, Math.round(bounds.width * scale) + paddingWidth)
    const height =
      settings.fixedHeight ?? Math.max(1, Math.round(bounds.height * scale) + paddingHeight)
    const translation = { x: padding.left - bounds.x * scale, y: padding.top - bounds.y * scale }
    const layers = placements.reverse().map(({ id, rect }) => ({
      id,
      rect: projectPlacement(rect, { scale, translation }),
    }))
    return {
      width,
      height,
      layers,
      gaps: [],
      scale,
      translation,
      issue: layoutIssue(width, height, layers),
    }
  }

  const horizontal = settings.mode === 'horizontal'
  const gaps: LayoutGap[] = []
  const plannedGaps = items.slice(0, -1).map((item, index) => {
    const key = gapKey(item.id, items[index + 1].id)
    return { key, pixels: settings.individualGaps?.[key] ?? settings.gap }
  })
  const gapsLength = plannedGaps.reduce((sum, gap) => sum + gap.pixels, 0)
  const mainLength = items.reduce(
    (sum, item) => sum + (horizontal ? item.widthPx : item.heightPx),
    0,
  )
  const crossLength = Math.max(...items.map((item) => (horizontal ? item.heightPx : item.widthPx)))
  const extraWidth = paddingWidth + (horizontal ? gapsLength : 0)
  const extraHeight = paddingHeight + (horizontal ? 0 : gapsLength)
  const contentWidth = horizontal ? mainLength : crossLength
  const contentHeight = horizontal ? crossLength : mainLength
  const scale = scaleToFit(contentWidth, contentHeight, extraWidth, extraHeight, settings)
  const width = settings.fixedWidth ?? Math.max(1, Math.round(contentWidth * scale) + extraWidth)
  const height =
    settings.fixedHeight ?? Math.max(1, Math.round(contentHeight * scale) + extraHeight)
  const crossSpace = Math.max(0, horizontal ? height - paddingHeight : width - paddingWidth)
  const mainStart = horizontal ? padding.left : padding.top
  const crossStart = horizontal ? padding.top : padding.left
  let sourceOffset = 0
  let gapOffset = 0

  const layers = items.map((item, index) => {
    const leading = mainStart + Math.round(sourceOffset * scale) + gapOffset
    sourceOffset += horizontal ? item.widthPx : item.heightPx
    const trailing = mainStart + Math.round(sourceOffset * scale) + gapOffset
    const crossSize = (horizontal ? item.heightPx : item.widthPx) * scale
    const crossOffset = Math.max(0, alignOffset(crossSpace - crossSize, settings.alignment))
    const crossFrom = crossStart + Math.round(crossOffset)
    const crossTo = crossStart + Math.round(crossOffset + crossSize)
    const rect = horizontal
      ? { x: leading, y: crossFrom, width: trailing - leading, height: crossTo - crossFrom }
      : { x: crossFrom, y: leading, width: crossTo - crossFrom, height: trailing - leading }
    const gap = plannedGaps[index]
    if (gap) {
      gaps.push({
        ...gap,
        rect: horizontal
          ? { x: trailing, y: crossStart, width: gap.pixels, height: crossSpace }
          : { x: crossStart, y: trailing, width: crossSpace, height: gap.pixels },
      })
      gapOffset += gap.pixels
    }
    return { id: item.id, rect }
  })

  return {
    width,
    height,
    layers,
    gaps,
    scale,
    translation: { x: padding.left, y: padding.top },
    issue: layoutIssue(width, height, layers),
  }
}
