<script setup vapor lang="ts">
import type { Point, Rect } from '../toolbox/toolboxApi'
import type { CollageAsset, CollageSettings } from './draft'
import type { ResizeHandle } from './freeLayout'
import type { FreePlacements, LayoutGeometry } from './layout'
import {
  computed,
  nextTick,
  onMounted,
  onUnmounted,
  ref,
  shallowRef,
  useTemplateRef,
  watch,
} from 'vue'
import CollagePreviewImage from './CollagePreviewImage.vue'
import { resizePlacement, snapTranslation } from './freeLayout'
import { boundsOf, projectPlacement } from './layout'

const props = defineProps<{
  assets: CollageAsset[]
  geometry: LayoutGeometry
  settings: CollageSettings
  background: string | null
  selected: string[]
  disabled: boolean
}>()

const emit = defineEmits<{
  select: [id: string, modifiers: { toggle: boolean; range: boolean }]
  selectItems: [ids: string[]]
  edit: [placements: FreePlacements]
  editGap: [index: number]
}>()

interface GestureFrame {
  pointer: number
  start: Point
  canvasOrigin: Point
  geometry: LayoutGeometry
  zoom: number
}

interface MoveGesture extends GestureFrame {
  kind: 'move'
  clicked: string
  ids: string[]
  bounds: Rect
  stationary: Rect[]
}

interface ResizeGesture extends GestureFrame {
  kind: 'resize'
  id: string
  handle: ResizeHandle
  rect: Rect
}

interface BoxGesture extends GestureFrame {
  kind: 'box'
  previous: string[]
}

type Gesture = MoveGesture | ResizeGesture | BoxGesture

const handles: ResizeHandle[] = ['n', 'ne', 'e', 'se', 's', 'sw', 'w', 'nw']
const viewport = useTemplateRef<HTMLElement>('viewport')
const canvas = useTemplateRef<HTMLElement>('canvas')
const viewportSize = shallowRef({ width: 0, height: 0 })
const zoomOverride = ref<number | null>(null)
const gesture = shallowRef<Gesture | null>(null)
const edited = shallowRef<FreePlacements | null>(null)
const selectionBox = shallowRef<Rect | null>(null)
const guides = shallowRef<{ x: number | null; y: number | null }>({ x: null, y: null })
const failedIds = shallowRef(new Set<string>())
const retry = ref(0)
const assetMap = computed(() => new Map(props.assets.map((asset) => [asset.id, asset])))
const failed = computed(() => props.assets.some(({ id }) => failedIds.value.has(id)))
const isFree = computed(() => props.settings.mode === 'free')
const frame = computed(() => gesture.value?.geometry ?? props.geometry)
const maxZoom = computed(() => Math.min(8, 32768 / Math.max(frame.value.width, frame.value.height)))
const fitZoom = computed(() =>
  Math.min(
    1,
    maxZoom.value,
    Math.max(1, viewportSize.value.width - 56) / frame.value.width,
    Math.max(1, viewportSize.value.height - 56) / frame.value.height,
  ),
)
const minZoom = computed(() => Math.min(fitZoom.value, 0.05))
const zoom = computed(() => {
  if (gesture.value) return gesture.value.zoom
  return zoomOverride.value === null
    ? fitZoom.value
    : Math.max(minZoom.value, Math.min(maxZoom.value, zoomOverride.value))
})
const percentage = computed(() =>
  zoom.value < 0.01 ? (zoom.value * 100).toFixed(1) : Math.round(zoom.value * 100),
)
const canvasWidth = computed(() => frame.value.width * zoom.value)
const canvasHeight = computed(() => frame.value.height * zoom.value)
const layers = computed(() => {
  const placements = edited.value
  return frame.value.layers.map(({ id, rect }) => ({
    id,
    rect: placements?.[id] ? projectPlacement(placements[id], frame.value) : rect,
    asset: assetMap.value.get(id),
  }))
})

function intersects(a: Rect, b: Rect) {
  return a.x < b.x + b.width && a.x + a.width > b.x && a.y < b.y + b.height && a.y + a.height > b.y
}

const highlight = computed(() => {
  const current = gesture.value
  const box = selectionBox.value
  if (current?.kind !== 'box' || !box) return props.selected
  const inside = layers.value.filter(({ rect }) => intersects(rect, box)).map(({ id }) => id)
  return [...new Set([...current.previous, ...inside])]
})

function layerStyle(rect: Rect) {
  const scale = zoom.value
  return {
    left: `${rect.x * scale}px`,
    top: `${rect.y * scale}px`,
    width: `${rect.width * scale}px`,
    height: `${rect.height * scale}px`,
  }
}

function markFailed(id: string, value: boolean) {
  const next = new Set(failedIds.value)
  if (value) next.add(id)
  else next.delete(id)
  failedIds.value = next
}

async function setZoom(next: number | null) {
  const field = viewport.value
  const layer = canvas.value
  if (!field || !layer || gesture.value) return
  const area = field.getBoundingClientRect()
  const bounds = layer.getBoundingClientRect()
  const x = area.left + field.clientWidth / 2
  const y = area.top + field.clientHeight / 2
  const centered = { x: (x - bounds.left) / zoom.value, y: (y - bounds.top) / zoom.value }
  zoomOverride.value = next
  await nextTick()
  const after = layer.getBoundingClientRect()
  field.scrollLeft += after.left + centered.x * zoom.value - x
  field.scrollTop += after.top + centered.y * zoom.value - y
}

function frameFor(event: PointerEvent): GestureFrame | null {
  if (event.button !== 0 || props.disabled || gesture.value || !viewport.value || !canvas.value)
    return null
  const bounds = canvas.value.getBoundingClientRect()
  viewport.value.setPointerCapture(event.pointerId)
  event.preventDefault()
  return {
    pointer: event.pointerId,
    start: { x: event.clientX, y: event.clientY },
    canvasOrigin: { x: bounds.left, y: bounds.top },
    geometry: props.geometry,
    zoom: zoom.value,
  }
}

function selectLayer(id: string, event: MouseEvent) {
  emit('select', id, { toggle: event.ctrlKey || event.metaKey, range: event.shiftKey })
}

function startMove(id: string, event: PointerEvent) {
  if (event.button !== 0 || props.disabled) return
  const free = props.settings.free
  if (
    !isFree.value ||
    event.ctrlKey ||
    event.metaKey ||
    event.shiftKey ||
    !free[id] ||
    frame.value.scale <= 0
  ) {
    selectLayer(id, event)
    return
  }
  const next = frameFor(event)
  if (!next) return
  const ids = props.selected.includes(id) ? props.selected.filter((item) => free[item]) : [id]
  emit('selectItems', ids)
  gesture.value = {
    ...next,
    kind: 'move',
    clicked: id,
    ids,
    bounds: boundsOf(ids.map((item) => free[item])),
    stationary: Object.entries(free)
      .filter(([item]) => !ids.includes(item))
      .map(([, rect]) => rect),
  }
}

function startResize(id: string, handle: ResizeHandle, event: PointerEvent) {
  const rect = props.settings.free[id]
  if (frame.value.scale <= 0 || !rect) return
  const next = frameFor(event)
  if (next) gesture.value = { ...next, kind: 'resize', id, handle, rect }
}

function startBox(event: PointerEvent) {
  if (event.button !== 0 || props.disabled || (event.target as HTMLElement).closest('button'))
    return
  if (!isFree.value || !props.assets.length) {
    emit('selectItems', [])
    return
  }
  const next = frameFor(event)
  if (next)
    gesture.value = {
      ...next,
      kind: 'box',
      previous: event.ctrlKey || event.metaKey ? props.selected : [],
    }
}

function updateGesture(event: PointerEvent) {
  const current = gesture.value
  if (!current || current.pointer !== event.pointerId) return
  const dx = event.clientX - current.start.x
  const dy = event.clientY - current.start.y
  if (!edited.value && !selectionBox.value && Math.hypot(dx, dy) < 3) return
  if (current.kind === 'box') {
    const origin = current.canvasOrigin
    selectionBox.value = {
      x: (Math.min(current.start.x, event.clientX) - origin.x) / current.zoom,
      y: (Math.min(current.start.y, event.clientY) - origin.y) / current.zoom,
      width: Math.abs(dx) / current.zoom,
      height: Math.abs(dy) / current.zoom,
    }
    return
  }
  const scale = current.zoom * current.geometry.scale
  const movement = { x: dx / scale, y: dy / scale }
  const placements = { ...props.settings.free }
  if (current.kind === 'resize') {
    placements[current.id] = resizePlacement(current.rect, current.handle, movement.x, movement.y)
  } else {
    const snapped =
      event.ctrlKey || event.metaKey
        ? { ...movement, guides: { x: null, y: null } }
        : snapTranslation(current.bounds, current.stationary, movement, 6 / scale)
    guides.value = snapped.guides
    for (const id of current.ids) {
      const rect = placements[id]
      placements[id] = { ...rect, x: rect.x + snapped.x, y: rect.y + snapped.y }
    }
  }
  edited.value = placements
}

function resetGesture() {
  const current = gesture.value
  gesture.value = null
  edited.value = null
  selectionBox.value = null
  guides.value = { x: null, y: null }
  if (current && viewport.value?.hasPointerCapture(current.pointer))
    viewport.value.releasePointerCapture(current.pointer)
}

function finishGesture(event: PointerEvent) {
  const current = gesture.value
  if (!current || current.pointer !== event.pointerId) return
  updateGesture(event)
  const placements = edited.value
  const ids = selectionBox.value
    ? highlight.value
    : current.kind === 'box'
      ? current.previous
      : null
  resetGesture()
  if (placements) emit('edit', placements)
  else if (ids) emit('selectItems', ids)
  else if (current.kind === 'move') selectLayer(current.clicked, event)
}

function guidePosition(axis: 'x' | 'y', position: number) {
  return `${(position * frame.value.scale + frame.value.translation[axis]) * zoom.value}px`
}

const observer = new ResizeObserver(() => {
  if (viewport.value)
    viewportSize.value = { width: viewport.value.clientWidth, height: viewport.value.clientHeight }
})

watch([() => props.geometry, () => props.disabled], resetGesture)
onMounted(() => {
  if (viewport.value) observer.observe(viewport.value)
})
onUnmounted(() => observer.disconnect())
</script>

<template>
  <div
    ref="viewport"
    class="collage-viewport"
    :class="{ 'is-free': isFree, 'is-interacting': gesture !== null }"
    aria-label="拼图预览"
    @pointerdown="startBox"
    @pointermove="updateGesture"
    @pointerup="finishGesture"
    @pointercancel="resetGesture"
    @lostpointercapture="resetGesture"
  >
    <div
      v-if="assets.length"
      class="collage-viewport-inner"
      :style="{ minWidth: `${canvasWidth + 56}px`, minHeight: `${canvasHeight + 56}px` }"
    >
      <div
        ref="canvas"
        class="collage-canvas"
        :style="{
          width: `${canvasWidth}px`,
          height: `${canvasHeight}px`,
          background: background || undefined,
        }"
      >
        <div
          v-for="layer in layers"
          :key="layer.id"
          class="collage-layer"
          :style="layerStyle(layer.rect)"
        >
          <button
            v-if="layer.asset"
            class="collage-layer-target"
            type="button"
            :tabindex="-1"
            :aria-label="layer.asset.name"
            :aria-pressed="selected.includes(layer.id)"
            :disabled="disabled"
            @pointerdown.stop="startMove(layer.id, $event)"
            @click="!$event.detail && selectLayer(layer.id, $event)"
          >
            <CollagePreviewImage
              :image="layer.asset.image"
              :retry="retry"
              @failed="markFailed(layer.id, $event)"
            />
          </button>
        </div>
        <div
          v-for="layer in layers.filter(({ id }) => highlight.includes(id))"
          :key="layer.id"
          class="collage-layer-outline"
          :style="layerStyle(layer.rect)"
          aria-hidden="true"
        >
          <span
            v-for="handle in isFree && highlight.length === 1 && !disabled && frame.scale > 0
              ? handles
              : []"
            :key="handle"
            class="collage-resize-handle"
            :data-handle="handle"
            @pointerdown.stop="startResize(layer.id, handle, $event)"
          />
        </div>
        <template v-if="settings.individualGaps !== null">
          <button
            v-for="(gap, index) in geometry.gaps"
            :key="gap.key"
            type="button"
            class="collage-gap-marker"
            :disabled="disabled"
            :style="{
              left: `${(gap.rect.x + gap.rect.width / 2) * zoom}px`,
              top: `${(gap.rect.y + gap.rect.height / 2) * zoom}px`,
            }"
            :title="`调整第 ${index + 1} 处间距`"
            :aria-label="`第 ${index + 1} 处间距：${gap.pixels} 像素`"
            @click="emit('editGap', index)"
          >
            {{ gap.pixels }}
          </button>
        </template>
        <div v-if="selectionBox" class="collage-selection-box" :style="layerStyle(selectionBox)" />
        <div
          v-if="guides.x !== null"
          class="collage-guide is-vertical"
          :style="{ left: guidePosition('x', guides.x) }"
        />
        <div
          v-if="guides.y !== null"
          class="collage-guide is-horizontal"
          :style="{ top: guidePosition('y', guides.y) }"
        />
      </div>
    </div>
    <slot v-else />
  </div>
  <footer class="collage-preview-bar">
    <button v-if="failed" class="toolbox-button" type="button" @click="retry++">重试预览</button>
    <div class="collage-zoom" role="group" aria-label="预览缩放">
      <button
        class="collage-icon-button"
        type="button"
        aria-label="缩小预览"
        :disabled="!assets.length || zoom <= minZoom"
        @click="setZoom(zoom / 1.25)"
      >
        −
      </button>
      <output aria-label="预览缩放比例">{{ percentage }}%</output>
      <button
        class="collage-icon-button"
        type="button"
        aria-label="放大预览"
        :disabled="!assets.length || zoom >= maxZoom"
        @click="setZoom(zoom * 1.25)"
      >
        +
      </button>
      <button
        class="toolbox-button"
        type="button"
        :disabled="!assets.length || zoomOverride === null"
        @click="setZoom(null)"
      >
        适合窗口
      </button>
    </div>
  </footer>
</template>
