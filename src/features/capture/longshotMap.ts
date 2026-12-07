import type { Rect } from '../toolbox/toolboxApi'
import type { LongshotSnapshot, ScrollAxis } from './captureMedia'
import { clamp } from './geometry'

type Size = Pick<Rect, 'width' | 'height'>
const overviewViewports = 3

export function fitLongshotMap(
  panel: Size,
  image: Pick<LongshotSnapshot, 'widthPx' | 'heightPx'>,
  axis: ScrollAxis,
  selection?: Size | null,
  viewport?: Rect,
) {
  if (panel.width <= 0 || panel.height <= 0 || image.widthPx <= 0 || image.heightPx <= 0)
    return null
  const vertical = axis === 'vertical'
  const panelLength = vertical ? panel.height : panel.width
  const imageLength = vertical ? image.heightPx : image.widthPx
  const crossScale = vertical ? panel.width / image.widthPx : panel.height / image.heightPx
  const viewportLength = vertical ? selection?.height : selection?.width
  const focusScale = viewportLength ? panelLength / (viewportLength * overviewViewports) : 0
  const scale = Math.min(crossScale, Math.max(panelLength / imageLength, focusScale))
  const center = viewport
    ? vertical
      ? viewport.y + viewport.height / 2
      : viewport.x + viewport.width / 2
    : 0
  const maxPan = imageLength * scale - panelLength
  const pan = maxPan > 0 ? clamp(panelLength / 2 - center * scale, -maxPan, 0) : 0
  return {
    x: vertical ? (panel.width - image.widthPx * scale) / 2 : pan,
    y: vertical ? pan : (panel.height - image.heightPx * scale) / 2,
    scale,
  }
}

export function longshotViewport(
  image: LongshotSnapshot,
  current: LongshotSnapshot,
  selection: Size,
  axis: ScrollAxis,
): Rect | null {
  if (image.longshotId !== current.longshotId || current.viewportOffsetPx === null) return null
  const width = Math.min(selection.width, image.widthPx)
  const height = Math.min(selection.height, image.heightPx)
  const offset = Math.max(0, current.viewportOffsetPx)
  return {
    x: axis === 'horizontal' ? Math.min(offset, image.widthPx - width) : 0,
    y: axis === 'vertical' ? Math.min(offset, image.heightPx - height) : 0,
    width,
    height,
  }
}
