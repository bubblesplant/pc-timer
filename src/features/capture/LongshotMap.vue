<script setup vapor lang="ts">
import type { Rect } from '../toolbox/toolboxApi'
import type { LongshotSnapshot, ScrollAxis } from './captureMedia'
import { computed, shallowRef, useTemplateRef, watchPostEffect } from 'vue'
import { fitLongshotMap, longshotViewport } from './longshotMap'
import { useLongshotPreview } from './useLongshotPreview'

const props = defineProps<{
  snapshot: LongshotSnapshot | null
  selection: Rect | null
  axis: ScrollAxis
  paused: boolean
}>()

const { preview, loading, error, retry } = useLongshotPreview(
  () => props.snapshot,
  () => !props.paused,
  () => props.axis,
)
const stage = useTemplateRef<HTMLDivElement>('map-stage')
const content = useTemplateRef<HTMLDivElement>('map-content')
const stageSize = shallowRef<Pick<Rect, 'width' | 'height'>>()
watchPostEffect((onCleanup) => {
  if (!stage.value) return
  const observer = new ResizeObserver(([entry]) => {
    if (!entry) return
    const { width, height } = entry.contentRect
    stageSize.value = { width, height }
  })
  observer.observe(stage.value)
  onCleanup(() => observer.disconnect())
})
watchPostEffect(() => {
  const container = content.value
  const canvas = preview.value?.atlas.canvas
  if (container && canvas && container.firstChild !== canvas) container.replaceChildren(canvas)
})

const viewport = computed(() => {
  const image = preview.value
  const { snapshot, selection, axis } = props
  return image && snapshot && selection ? longshotViewport(image, snapshot, selection, axis) : null
})
const marker = computed<{ longshotId: string; rect: Rect } | null>((previous) => {
  const image = preview.value
  if (!image || image.longshotId !== props.snapshot?.longshotId) return null
  if (viewport.value) return { longshotId: image.longshotId, rect: viewport.value }
  return previous?.longshotId === image.longshotId ? previous : null
})
const layout = computed(() =>
  stageSize.value && preview.value
    ? fitLongshotMap(
        stageSize.value,
        preview.value,
        props.axis,
        props.selection,
        marker.value?.rect,
      )
    : null,
)
function mapTransform(left: number, top: number, scale: number) {
  return `translate(${left}px, ${top}px) scale(${scale})`
}

const contentStyle = computed(() => {
  const image = preview.value
  const map = layout.value
  if (!image || !map) return undefined
  return {
    width: `${image.widthPx}px`,
    height: `${image.heightPx}px`,
    transform: mapTransform(map.x, map.y, map.scale),
  }
})
const markerStyle = computed(() => {
  const rect = marker.value?.rect
  const map = layout.value
  if (!rect || !map) return undefined
  return {
    transform: mapTransform(map.x + rect.x * map.scale, map.y + rect.y * map.scale, map.scale),
  }
})
const caption = computed(() => {
  if (!preview.value) return ''
  const progress = `已拼接 ${preview.value.sections} 段`
  if (!viewport.value) return progress
  const offset = props.axis === 'vertical' ? viewport.value.y : viewport.value.x
  return offset === props.snapshot?.viewportOffsetPx
    ? `${progress}，绿框标出当前画面位置`
    : `${progress}，绿框暂留在预览末段`
})
</script>

<template>
  <figure class="longshot-map" aria-label="长截图小地图" :aria-busy="loading">
    <div ref="map-stage" class="longshot-map-stage">
      <div v-if="preview && layout" class="longshot-map-image" :aria-label="caption" role="img">
        <div
          ref="map-content"
          class="longshot-map-content"
          :style="contentStyle"
          aria-hidden="true"
        />
        <svg v-if="marker" class="longshot-map-frame" aria-hidden="true">
          <g
            class="longshot-map-marker"
            :class="{ 'is-unlocated': !viewport }"
            :style="markerStyle"
          >
            <rect
              class="longshot-map-outline"
              :width="marker.rect.width"
              :height="marker.rect.height"
              vector-effect="non-scaling-stroke"
            />
            <rect
              class="longshot-map-viewport"
              :width="marker.rect.width"
              :height="marker.rect.height"
              vector-effect="non-scaling-stroke"
            />
          </g>
        </svg>
      </div>
    </div>
    <span v-if="(!preview || !layout) && !error" class="longshot-map-empty">正在生成预览…</span>
    <button
      v-if="error"
      class="toolbox-button map-retry"
      type="button"
      :disabled="paused || loading"
      :title="error"
      @click="retry"
    >
      重试预览
    </button>
  </figure>
</template>

<style scoped>
.longshot-map {
  --map-slide: 80ms linear;

  position: relative;
  display: grid;
  min-width: 0;
  min-height: 0;
  place-items: center;
  margin: 0;
  padding: 6px;
  overflow: hidden;
  border: 1px solid var(--paper-edge);
  border-radius: 7px;
  background: var(--paper-recessed);
}

.longshot-map-stage {
  position: absolute;
  inset: 6px;
  overflow: hidden;
  pointer-events: none;
}

.longshot-map-image,
.longshot-map-frame {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
}

.longshot-map-content {
  position: absolute;
  overflow: hidden;
}

.longshot-map-content,
.longshot-map-marker {
  transform-origin: 0 0;
  transition: transform var(--map-slide);
}

.longshot-map-marker {
  transition:
    transform var(--map-slide),
    opacity 90ms ease-out;
}

.longshot-map-marker.is-unlocated {
  opacity: 0;
}

@media (prefers-reduced-motion: reduce) {
  .longshot-map-content,
  .longshot-map-marker {
    transition: none;
  }
}

.longshot-map-outline,
.longshot-map-viewport {
  fill: none;
}

.longshot-map-outline {
  stroke: #fff;
  stroke-width: 4;
}

.longshot-map-viewport {
  stroke: #12805b;
  stroke-width: 2;
}

.longshot-map-empty {
  color: var(--muted-ink);
  font-size: 11px;
  text-align: center;
}

.map-retry {
  position: absolute;
  z-index: 1;
  right: 5px;
  bottom: 5px;
  min-height: 24px;
  padding: 2px 5px;
  font-size: 11px;
}
</style>
