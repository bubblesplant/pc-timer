import type { ScrollAxis } from './captureMedia'

const maxCross = 512
const maxLength = 4_096
const minCapacity = 128

export interface LongshotAtlas {
  canvas: HTMLCanvasElement
  scale: number
  cross: number
  length: number
}

export function appendLongshotStrip(
  previous: LongshotAtlas | undefined,
  strip: HTMLImageElement,
  { widthPx, heightPx }: { widthPx: number; heightPx: number },
  axis: ScrollAxis,
): LongshotAtlas {
  const vertical = axis === 'vertical'
  const orient = (cross: number, length: number) => (vertical ? [cross, length] : [length, cross])
  const [cross, length] = orient(widthPx, heightPx)
  const before = previous?.length ?? 0
  if (cross <= 0 || length <= before || (previous && cross !== previous.cross)) {
    throw new Error('长截图预览尺寸与已拼接画面不符。')
  }

  let scale = previous?.scale ?? Math.min(1, maxCross / cross)
  while (Math.ceil(length * scale) > maxLength) scale /= 2
  const rasterCross = Math.max(1, Math.round(cross * scale))
  const end = Math.ceil(length * scale)
  const canReuse =
    previous?.scale === scale && end <= (vertical ? previous.canvas.height : previous.canvas.width)
  const canvas = canReuse ? previous.canvas : document.createElement('canvas')
  if (!canReuse) {
    const capacity = Math.max(minCapacity, 2 ** Math.ceil(Math.log2(end)))
    const [width, height] = orient(rasterCross, capacity)
    canvas.width = width
    canvas.height = height
    const [displayWidth, displayHeight] = orient(cross, capacity / scale)
    canvas.style.width = `${displayWidth}px`
    canvas.style.height = `${displayHeight}px`
    canvas.style.display = 'block'
  }
  const context = canvas.getContext('2d')
  if (!context) throw new Error('无法绘制长截图预览。')

  if (!canReuse && previous) {
    const oldCross = vertical ? previous.canvas.width : previous.canvas.height
    const [oldWidth, oldHeight] = orient(oldCross, Math.ceil(before * previous.scale))
    const [width, height] = orient(rasterCross, Math.ceil(before * scale))
    context.drawImage(previous.canvas, 0, 0, oldWidth, oldHeight, 0, 0, width, height)
  }
  const start = Math.floor(before * scale)
  const [left, top] = orient(0, start)
  const [width, height] = orient(rasterCross, end - start)
  context.drawImage(strip, left, top, width, height)
  return { canvas, scale, cross, length }
}
