<script setup vapor lang="ts">
import type { Point } from '../toolbox/toolboxApi'
import type { OcrDocument, OcrTextRange } from './ocrWords'
import { computed, onMounted, onUnmounted, ref, shallowRef, useTemplateRef, watch } from 'vue'
import { pinTextCaret, pinTextHighlights, pinTextLayout } from './pinTextSelection'

const COPY_MENU_WIDTH = 96
const COPY_MENU_HEIGHT = 30
const COPY_MENU_GAP = 6
const COPY_MENU_INSET = 4

const props = defineProps<{
  width: number
  height: number
  document: OcrDocument
  selection: OcrTextRange | null
  copying: boolean
}>()
const emit = defineEmits<{ select: [range: OcrTextRange | null]; copy: [] }>()
const layer = useTemplateRef<SVGSVGElement>('text-layer')
const overText = ref(false)
const showCopy = ref(false)
const copyPoint = shallowRef<Point | null>(null)
const layout = computed(() => pinTextLayout(props.document.words, props.document.text))
const highlights = computed(() =>
  props.selection ? pinTextHighlights(layout.value, props.selection) : [],
)
let drag: { pointerId: number; origin: Point; anchor: number; focus: number } | null = null

function caretAt(event: PointerEvent, nearbyOnly: boolean) {
  const transform = layer.value?.getScreenCTM()
  if (!transform) return null
  const scale = Math.hypot(transform.a, transform.b)
  if (!scale) return null
  const point = new DOMPoint(event.clientX, event.clientY).matrixTransform(transform.inverse())
  return pinTextCaret(layout.value, point, nearbyOnly ? 8 / scale : undefined)
}

function begin(event: PointerEvent) {
  const surface = layer.value
  if (!surface || !event.isPrimary || event.button !== 0 || event.altKey || drag) return
  const anchor = caretAt(event, true)
  if (anchor === null) return
  event.preventDefault()
  surface.focus({ preventScroll: true })
  surface.setPointerCapture(event.pointerId)
  drag = {
    pointerId: event.pointerId,
    origin: { x: event.clientX, y: event.clientY },
    anchor,
    focus: anchor,
  }
  overText.value = true
  showCopy.value = false
  emit('select', null)
}

function move(event: PointerEvent) {
  if (!event.isPrimary) return
  if (!drag) {
    overText.value = !event.altKey && caretAt(event, true) !== null
    return
  }
  if (drag.pointerId !== event.pointerId) return
  const { anchor, origin } = drag
  const focus =
    event.clientX === origin.x && event.clientY === origin.y ? anchor : caretAt(event, false)
  if (focus === null || focus === drag.focus) return
  drag.focus = focus
  emit(
    'select',
    anchor === focus ? null : { start: Math.min(anchor, focus), end: Math.max(anchor, focus) },
  )
}

function cancel(event: PointerEvent) {
  if (drag?.pointerId !== event.pointerId) return
  drag = null
  overText.value = false
  emit('select', null)
}

function end(event: PointerEvent) {
  if (drag?.pointerId !== event.pointerId) return
  move(event)
  showCopy.value = drag.anchor !== drag.focus
  drag = null
}

function positionCopy() {
  const first = highlights.value[0]
  const last = highlights.value.at(-1)
  const transform = layer.value?.getScreenCTM()
  if (!showCopy.value || !first || !last || !transform) {
    copyPoint.value = null
    return
  }
  const { innerWidth, innerHeight } = window
  const width = Math.min(COPY_MENU_WIDTH, innerWidth - COPY_MENU_INSET * 2)
  const height = Math.min(COPY_MENU_HEIGHT, innerHeight - COPY_MENU_INSET * 2)
  const start = new DOMPoint(first.x + first.width / 2, first.y).matrixTransform(transform)
  const end = new DOMPoint(last.x + last.width / 2, last.y + last.height).matrixTransform(transform)
  const spaceAbove = start.y - COPY_MENU_GAP - COPY_MENU_INSET
  const spaceBelow = innerHeight - end.y - COPY_MENU_GAP - COPY_MENU_INSET
  const above = spaceAbove >= height || spaceAbove >= spaceBelow
  const center = above ? start.x : end.x
  const top = above ? start.y - COPY_MENU_GAP - height : end.y + COPY_MENU_GAP
  copyPoint.value = {
    x: Math.max(
      COPY_MENU_INSET,
      Math.min(center - width / 2, innerWidth - width - COPY_MENU_INSET),
    ),
    y: Math.max(COPY_MENU_INSET, Math.min(top, innerHeight - height - COPY_MENU_INSET)),
  }
}

watch([highlights, showCopy], positionCopy, { flush: 'post' })
onMounted(() => window.addEventListener('resize', positionCopy))
onUnmounted(() => window.removeEventListener('resize', positionCopy))
</script>

<template>
  <div class="pin-text-layer">
    <svg
      ref="text-layer"
      class="pin-text-surface"
      :class="{ 'is-on-text': overText }"
      role="group"
      aria-label="贴图文字，Ctrl+A 全选，Ctrl+C 复制选中文字，Shift+C 复制全文"
      tabindex="-1"
      :viewBox="`0 0 ${width} ${height}`"
      preserveAspectRatio="xMidYMid meet"
      @pointerdown="begin"
      @pointermove="move"
      @pointerleave="overText = false"
      @pointerup="end"
      @pointercancel="cancel"
      @lostpointercapture="cancel"
    >
      <rect :width="width" :height="height" fill="transparent" />
      <rect
        v-for="(rect, index) in highlights"
        :key="index"
        class="pin-text-highlight"
        :x="rect.x"
        :y="rect.y"
        :width="rect.width"
        :height="rect.height"
      />
    </svg>
    <button
      v-if="selection && showCopy && copyPoint"
      type="button"
      class="pin-copy-text"
      :style="{ left: `${copyPoint.x}px`, top: `${copyPoint.y}px` }"
      :disabled="copying"
      title="复制选中文字（Ctrl+C）"
      @pointerdown.stop
      @click="emit('copy')"
    >
      <svg viewBox="0 0 16 16" fill="none" aria-hidden="true">
        <rect x="2.5" y="5.5" width="8" height="8" rx="1.5" />
        <path d="M6 3h5.5A1.5 1.5 0 0 1 13 4.5V10" />
      </svg>
      复制文字
    </button>
  </div>
</template>

<style scoped>
.pin-text-layer {
  position: absolute;
  inset: 0;
  pointer-events: none;
}

.pin-text-surface {
  display: block;
  width: 100%;
  height: 100%;
  outline: none;
  stroke: none;
  pointer-events: auto;
  touch-action: none;
}

.pin-text-surface.is-on-text {
  cursor: text;
}

.pin-text-highlight {
  fill: #4a9bff66;
  pointer-events: none;
}

.pin-copy-text {
  position: fixed;
  z-index: 1;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 5px;
  width: 96px;
  max-width: calc(100% - 8px);
  height: 30px;
  max-height: calc(100% - 8px);
  padding: 0 4px;
  overflow: hidden;
  border: 0;
  border-radius: 6px;
  background: #303238;
  box-shadow: 0 2px 8px #17202f66;
  color: #fff;
  font-size: 12px;
  font-weight: 600;
  white-space: nowrap;
  pointer-events: auto;
}

.pin-copy-text svg {
  width: 14px;
  height: 14px;
}

.pin-copy-text:hover:not(:disabled) {
  background: #424b59;
}

.pin-copy-text:focus-visible {
  outline: 2px solid #9acaff;
  outline-offset: -2px;
}
</style>
