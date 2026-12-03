<script setup vapor lang="ts">
import type { Annotation, Point } from '../toolbox/toolboxApi'
import { computed } from 'vue'
import { arrowPreview } from './annotationGeometry'

const props = defineProps<{
  mark: Exclude<Annotation, { kind: 'mosaic' | 'mosaicBrush' }>
  viewBox: string
}>()

const pathPoints = computed(() => {
  const mark = props.mark
  let points: Point[]
  if (mark.kind === 'arrow') points = arrowPreview(mark.start, mark.end, mark.stroke.widthPx)
  else if (mark.kind === 'pen') points = mark.points
  else return ''
  return points.map(({ x, y }) => `${x},${y}`).join(' ')
})
</script>

<template>
  <svg class="annotation-preview" :viewBox="viewBox" preserveAspectRatio="none" aria-hidden="true">
    <rect
      v-if="mark.kind === 'rectangle'"
      :x="mark.bounds.x"
      :y="mark.bounds.y"
      :width="Math.max(0, mark.bounds.width - 1)"
      :height="Math.max(0, mark.bounds.height - 1)"
      :stroke="mark.stroke.color"
      :stroke-width="mark.stroke.widthPx"
      transform="translate(0.5 0.5)"
      fill="none"
      stroke-linejoin="round"
    />
    <polyline
      v-if="mark.kind === 'arrow' || mark.kind === 'pen'"
      :points="pathPoints"
      :stroke="mark.stroke.color"
      :stroke-width="mark.stroke.widthPx"
      transform="translate(0.5 0.5)"
      stroke-linecap="round"
      stroke-linejoin="round"
      fill="none"
    />
    <text
      v-if="mark.kind === 'text'"
      :x="mark.position.x"
      :y="mark.position.y + mark.fontSizePx"
      :fill="mark.color"
      :font-size="mark.fontSizePx"
      font-family="Microsoft YaHei UI, sans-serif"
      xml:space="preserve">
      <tspan
        v-for="(line, index) in mark.text.split('\n')"
        :key="index"
        :x="mark.position.x"
        :dy="index === 0 ? 0 : mark.fontSizePx * 2"
      >{{ line }}</tspan>
    </text>
  </svg>
</template>

<style scoped>
.annotation-preview {
  position: absolute;
  inset: 0;
  display: block;
  width: 100%;
  height: 100%;
  pointer-events: none;
}
</style>
