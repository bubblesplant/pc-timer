<script setup vapor lang="ts">
import type { Point, Rect } from '../toolbox/toolboxApi'
import { useTemplateRef, watchEffect } from 'vue'
import type { PreviewElement } from './previewElement'
import { previewHeight, previewWidth } from './previewElement'

type MosaicDraft =
  | { kind: 'brush'; points: Point[]; widthPx: number }
  | { kind: 'rectangle'; bounds: Rect }

const props = defineProps<{
  source: PreviewElement
  imageWidth: number
  imageHeight: number
  draft: MosaicDraft
  blockSizePx: number
}>()

const surface = useTemplateRef<HTMLCanvasElement>('preview')
const grid = document.createElement('canvas')
let gridSource: PreviewElement | null = null
let gridBlockSize = 0

watchEffect(
  (cleanup) => {
    const canvas = surface.value
    const { source, imageWidth, imageHeight, draft, blockSizePx } = props
    const sourceWidth = source ? previewWidth(source) : 0
    const sourceHeight = source ? previewHeight(source) : 0
    if (!canvas || !sourceWidth || (draft.kind === 'brush' && draft.points.length < 2)) return

    const frame = window.requestAnimationFrame(() => {
      const context = canvas.getContext('2d')
      if (!context) return
      if (gridSource !== source || gridBlockSize !== blockSizePx) {
        grid.width = Math.ceil(imageWidth / blockSizePx)
        grid.height = Math.ceil(imageHeight / blockSizePx)
        const cells = grid.getContext('2d')
        if (!cells) return
        cells.imageSmoothingQuality = 'high'
        cells.drawImage(source, 0, 0, grid.width, grid.height)
        gridSource = source
        gridBlockSize = blockSizePx
      }

      if (canvas.width !== sourceWidth) canvas.width = sourceWidth
      if (canvas.height !== sourceHeight) canvas.height = sourceHeight
      context.clearRect(0, 0, canvas.width, canvas.height)
      context.save()
      context.scale(canvas.width / imageWidth, canvas.height / imageHeight)
      if (draft.kind === 'rectangle') {
        const { x, y, width, height } = draft.bounds
        context.fillRect(x, y, width, height)
      } else {
        const start = draft.points[0]!
        context.lineWidth = draft.widthPx
        context.lineCap = 'round'
        context.lineJoin = 'round'
        context.beginPath()
        context.moveTo(start!.x, start!.y)
        for (const point of draft.points) context.lineTo(point.x, point.y)
        context.stroke()
      }
      context.globalCompositeOperation = 'source-in'
      context.imageSmoothingEnabled = false
      context.drawImage(grid, 0, 0, imageWidth, imageHeight)
      context.restore()
    })
    cleanup(() => window.cancelAnimationFrame(frame))
  },
  { flush: 'post' },
)
</script>

<template>
  <canvas ref="preview" class="mosaic-preview" aria-hidden="true" />
</template>

<style scoped>
.mosaic-preview {
  position: absolute;
  inset: 0;
  display: block;
  width: 100%;
  height: 100%;
  pointer-events: none;
}
</style>
