import type { Rect } from '../toolbox/toolboxApi'
import type { LongshotSnapshot, ScrollAxis } from './captureMedia'

type Size = Pick<Rect, 'width' | 'height'>

export function fitLongshotMap(
  panel: Size,
  image: Pick<LongshotSnapshot, 'widthPx' | 'heightPx'>,
  axis: ScrollAxis,
) {
  if (panel.width <= 0 || panel.height <= 0 || image.widthPx <= 0 || image.heightPx <= 0)
    return null
  const scale = Math.min(panel.width / image.widthPx, panel.height / image.heightPx)
  return {
    x: axis === 'vertical' ? (panel.width - image.widthPx * scale) / 2 : 0,
    y: axis === 'horizontal' ? (panel.height - image.heightPx * scale) / 2 : 0,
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
