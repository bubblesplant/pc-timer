<script setup vapor lang="ts">
import type { UnlistenFn } from '@tauri-apps/api/event'
import type { Capabilities, CaptureSnapshot, ImageRef, Point, Rect } from '../toolbox/toolboxApi'
import { computed, onMounted, onUnmounted, ref, shallowRef, watch } from 'vue'
import {
  activeCapture,
  readCaptureUrl,
  toolboxError,
  toolboxListen,
  toolboxRequest,
} from '../toolbox/toolboxApi'
import { clamp, clientToScreen, rectBetween, screenToClient } from './geometry'
import ImageEditor from './ImageEditor.vue'
import { usePngPreview } from './usePngPreview'

interface SelectionDrag {
  pointerId: number
  start: Point
  point: Point
  sizeOffset: Point
}

const props = defineProps<{ sessionId: string; monitorId: string }>()
const previewRetryDelays = [120, 240, 480, 800, 1_200]
const snapshot = shallowRef<CaptureSnapshot | null>(null)
const capabilities = shallowRef<Capabilities | null>(null)
const selection = shallowRef<Rect | null>(null)
const editedImage = shallowRef<ImageRef | null>(null)
const drag = shallowRef<SelectionDrag | null>(null)
const { url: preview, replace: replacePreview } = usePngPreview()
const submitting = ref(false)
const pending = ref<'finish' | 'cancel' | 'cancel-selection' | null>(null)
const error = ref('')
const viewport = shallowRef({ width: window.innerWidth, height: window.innerHeight })
const monitor = computed(() =>
  snapshot.value?.monitors.find((display) => display.monitorId === props.monitorId),
)
const canSelect = computed(
  () => snapshot.value?.state === 'selecting' && Boolean(monitor.value && preview.value),
)
const displayRect = computed(() => {
  const chosen = snapshot.value?.state === 'editing' ? snapshot.value.selection : selection.value
  return chosen && monitor.value
    ? screenToClient(chosen, monitor.value.boundsPx, viewport.value)
    : null
})
const onThisScreen = computed(() => {
  const rect = displayRect.value
  return Boolean(
    rect &&
    rect.x >= -0.1 &&
    rect.y >= -0.1 &&
    rect.x + rect.width <= viewport.value.width + 0.1 &&
    rect.y + rect.height <= viewport.value.height + 0.1,
  )
})
const workArea = computed(() =>
  monitor.value
    ? screenToClient(monitor.value.workAreaPx, monitor.value.boundsPx, viewport.value)
    : null,
)
const selectionStyle = computed(() => {
  const rect = displayRect.value
  if (!rect) return undefined
  return {
    left: `${rect.x}px`,
    top: `${rect.y}px`,
    width: `${rect.width}px`,
    height: `${rect.height}px`,
  }
})
const status = computed(() => {
  if (error.value) return error.value
  if (pending.value === 'cancel-selection') return '正在关闭截图…'
  if (canSelect.value) return submitting.value ? '正在生成截图…' : ''
  if (snapshot.value?.state === 'editing') return ''
  return snapshot.value?.state === 'finished' || snapshot.value?.state === 'cancelled'
    ? '正在关闭截图…'
    : '正在准备桌面选区…'
})

let mounted = false
let unlisten: UnlistenFn | undefined
let previewRevision = 0

function accept(next: CaptureSnapshot) {
  if (!mounted || next.sessionId !== props.sessionId) return
  if (snapshot.value && next.revision <= snapshot.value.revision) return
  snapshot.value = next
  if (!activeCapture(next)) replacePreview()
  if (
    next.state === 'editing' &&
    next.image &&
    (!editedImage.value || editedImage.value.assetId !== next.image.assetId)
  ) {
    editedImage.value = next.image
  }
  if (next.state === 'failed') error.value = toolboxError(next.error, '无法完成截图，请重新框选。')
}

async function getSnapshot() {
  accept(await toolboxRequest<CaptureSnapshot>('capture_get', { sessionId: props.sessionId }))
}

async function loadPreview() {
  const display = monitor.value
  if (!display) return
  const sequence = ++previewRevision
  const current = () =>
    mounted &&
    sequence === previewRevision &&
    snapshot.value !== null &&
    activeCapture(snapshot.value)
  let attempts = 0
  while (current()) {
    try {
      const url = await readCaptureUrl(
        props.sessionId,
        props.monitorId,
        Math.max(display.previewWidthPx, display.previewHeightPx),
      )
      replacePreview(url, current())
      return
    } catch (failure) {
      if (!current()) return
      const delay = previewRetryDelays[attempts]
      if (
        delay === undefined ||
        !failure ||
        typeof failure !== 'object' ||
        !('code' in failure && failure.code === 'BUSY') ||
        !('retryable' in failure && failure.retryable === true)
      ) {
        error.value = toolboxError(failure, '无法读取冻结画面。')
        return
      }
      attempts++
      await new Promise<void>((resolve) => window.setTimeout(resolve, delay))
    }
  }
}

watch(
  () => monitor.value?.monitorId,
  (id) => {
    if (id) void loadPreview()
  },
)

function screenPoint(event: PointerEvent) {
  if (!monitor.value) return null
  return clientToScreen(
    { x: event.clientX, y: event.clientY },
    monitor.value.boundsPx,
    viewport.value,
  )
}

function adjustedEdge(start: number, point: number, offset: number, min: number, max: number) {
  const direction = Math.sign(point - start)
  if (!direction) return start
  const limit = direction > 0 ? max - start : start - min
  return start + direction * clamp(Math.abs(point - start) + offset, 1, limit)
}

function dragRectangle(current: SelectionDrag, bounds: Rect) {
  const { start, point, sizeOffset } = current
  return rectBetween(start, {
    x: adjustedEdge(start.x, point.x, sizeOffset.x, bounds.x, bounds.x + bounds.width),
    y: adjustedEdge(start.y, point.y, sizeOffset.y, bounds.y, bounds.y + bounds.height),
  })
}

function beginDrag(event: PointerEvent) {
  if (!canSelect.value || submitting.value || pending.value || drag.value || event.button !== 0)
    return
  const start = screenPoint(event)
  if (!start) return
  error.value = ''
  drag.value = { pointerId: event.pointerId, start, point: start, sizeOffset: { x: 0, y: 0 } }
  selection.value = rectBetween(start, start)
  const surface = event.currentTarget as HTMLElement
  surface.setPointerCapture(event.pointerId)
  event.preventDefault()
}

function updateDrag(event: PointerEvent) {
  const current = drag.value
  const bounds = monitor.value?.boundsPx
  if (!current || current.pointerId !== event.pointerId || !bounds) return
  const point = screenPoint(event)
  if (!point) return
  const next = { ...current, point }
  drag.value = next
  selection.value = dragRectangle(next, bounds)
}

function resizeDrag(event: WheelEvent) {
  const current = drag.value
  const bounds = monitor.value?.boundsPx
  const rectangle = selection.value
  const { deltaMode, deltaX, deltaY, ctrlKey, shiftKey } = event
  if (!current || !bounds || !rectangle?.width || !rectangle.height) return
  if (ctrlKey || shiftKey || Math.abs(deltaY) <= Math.abs(deltaX)) return
  event.preventDefault()

  const base = rectBetween(current.start, current.point)
  const step =
    deltaMode === WheelEvent.DOM_DELTA_PIXEL ? clamp(Math.round(Math.abs(deltaY) / 3), 1, 16) : 16
  const change = -Math.sign(deltaY) * step
  const next = {
    ...current,
    sizeOffset: {
      x: rectangle.width - base.width + change,
      y: rectangle.height - base.height + change,
    },
  }
  const resized = dragRectangle(next, bounds)
  drag.value = {
    ...next,
    sizeOffset: { x: resized.width - base.width, y: resized.height - base.height },
  }
  selection.value = resized
}

function endDrag(event: PointerEvent) {
  if (drag.value?.pointerId !== event.pointerId) return
  updateDrag(event)
  drag.value = null
  const rectangle = selection.value
  if (!rectangle?.width || !rectangle.height) {
    selection.value = null
    return
  }
  void submitSelection(rectangle)
}

function discardDrag(event?: PointerEvent) {
  if (!drag.value || (event && drag.value.pointerId !== event.pointerId)) return
  drag.value = null
  selection.value = null
}

async function submitSelection(rectangle: Rect) {
  const current = snapshot.value
  if (!canSelect.value || !current || submitting.value || pending.value) return
  submitting.value = true
  try {
    const updated = await toolboxRequest<CaptureSnapshot>('capture_update', {
      sessionId: props.sessionId,
      expectedRevision: current.revision,
      topologyEpoch: current.topologyEpoch,
      selection: rectangle,
    })
    accept(updated)
    if (!mounted || pending.value || snapshot.value?.state !== 'selecting') return
    if (snapshot.value.revision !== updated.revision) throw new Error('选区已变化，请重新框选。')
    accept(
      await toolboxRequest<CaptureSnapshot>('capture_commit', {
        sessionId: props.sessionId,
        expectedRevision: updated.revision,
      }),
    )
  } catch (failure) {
    if (mounted && !pending.value && snapshot.value?.state === 'selecting') {
      selection.value = null
      error.value = toolboxError(failure, '无法生成截图，请重新框选。')
      await getSnapshot().catch(() => undefined)
    }
  } finally {
    if (mounted) submitting.value = false
  }
}

async function finish(image: ImageRef) {
  const current = snapshot.value
  if (pending.value || current?.state !== 'editing') return
  pending.value = 'finish'
  error.value = ''
  try {
    accept(
      await toolboxRequest<CaptureSnapshot>('capture_finish', {
        sessionId: props.sessionId,
        expectedRevision: current.revision,
        image,
      }),
    )
  } catch (failure) {
    if (mounted) error.value = toolboxError(failure, '成图没有交回主窗，请重试完成。')
    await getSnapshot().catch(() => undefined)
  } finally {
    if (mounted) pending.value = null
  }
}

async function cancel() {
  if (pending.value || (snapshot.value && !activeCapture(snapshot.value))) return
  pending.value = snapshot.value?.state === 'editing' ? 'cancel' : 'cancel-selection'
  discardDrag()
  error.value = ''
  try {
    accept(await toolboxRequest<CaptureSnapshot>('capture_cancel', { sessionId: props.sessionId }))
  } catch (failure) {
    if (mounted) error.value = toolboxError(failure, '无法关闭截图，请重试。')
  } finally {
    if (mounted) pending.value = null
  }
}

async function connect() {
  try {
    const detach = await toolboxListen<CaptureSnapshot>('toolbox-capture-changed', accept)
    if (!mounted) {
      detach()
      return
    }
    unlisten = detach
    await getSnapshot()
  } catch (failure) {
    if (mounted) error.value = toolboxError(failure, '未能连接截图窗口。')
  }
}

function resize() {
  viewport.value = { width: window.innerWidth, height: window.innerHeight }
}

function handleKey(event: KeyboardEvent) {
  if (event.key !== 'Escape' || (snapshot.value?.state === 'editing' && onThisScreen.value)) return
  event.preventDefault()
  void cancel()
}

onMounted(() => {
  mounted = true
  window.addEventListener('resize', resize)
  window.addEventListener('keydown', handleKey)
  void connect()
  void toolboxRequest<Capabilities>('capabilities')
    .then((result) => {
      if (mounted) capabilities.value = result
    })
    .catch(() => undefined)
})

onUnmounted(() => {
  mounted = false
  window.removeEventListener('resize', resize)
  window.removeEventListener('keydown', handleKey)
  unlisten?.()
})
</script>

<template>
  <main class="capture-overlay" aria-label="桌面区域截图">
    <img v-if="preview" class="capture-frozen" :src="preview" alt="" draggable="false" />
    <div
      v-if="canSelect"
      class="capture-selection"
      @pointerdown="beginDrag"
      @pointermove="updateDrag"
      @pointerup="endDrag"
      @pointercancel="discardDrag"
      @lostpointercapture="discardDrag"
      @wheel="resizeDrag"
    >
      <div v-if="selection && displayRect" class="selection-box" :style="selectionStyle">
        <span class="selection-dimensions" :class="{ 'inside-box': displayRect.y < 27 }">
          {{ selection.width }} × {{ selection.height }}
        </span>
      </div>
      <span v-else class="capture-instructions">
        拖动框选 · 按住左键，上滚放大、下滚缩小 · 松手后编辑 · Esc 取消
      </span>
    </div>

    <ImageEditor
      v-if="
        snapshot?.state === 'editing' &&
        pending !== 'cancel-selection' &&
        editedImage &&
        displayRect &&
        workArea &&
        onThisScreen
      "
      :image="editedImage"
      :anchor="displayRect"
      :work-area="workArea"
      :languages="capabilities?.ocrLanguages"
      :ocr-unavailable="capabilities?.disabledReasons.ocr"
      :png-supported="
        capabilities
          ? capabilities.imageFormats.some((format) => format.toLowerCase() === 'png')
          : true
      "
      :finishing="Boolean(pending)"
      @edit="editedImage = $event"
      @finish="finish"
      @close="cancel"
    />

    <div v-if="status" class="capture-toast" role="status">
      <span>{{ status }}</span>
      <button
        v-if="error && (!snapshot || activeCapture(snapshot))"
        type="button"
        class="toolbox-button"
        :disabled="Boolean(pending)"
        @click="cancel"
      >
        取消截图
      </button>
    </div>
  </main>
</template>

<style scoped>
.capture-overlay {
  position: fixed;
  inset: 0;
  overflow: hidden;
  background: #1b172f;
  user-select: none;
}

.capture-frozen,
.capture-selection {
  position: absolute;
  inset: 0;
  display: block;
  width: 100%;
  height: 100%;
}

.capture-frozen {
  object-fit: fill;
  pointer-events: none;
}

.capture-selection {
  cursor: crosshair;
  touch-action: none;
}

.capture-selection:not(:has(.selection-box)) {
  background: #1c12244f;
}

.selection-box {
  position: absolute;
  border: 2px solid var(--selection);
  box-shadow: 0 0 0 200vmax #19142d8a;
  pointer-events: none;
}

.selection-dimensions {
  position: absolute;
  bottom: calc(100% + 5px);
  left: 0;
  padding: 2px 8px;
  border-radius: 7px;
  background: #2d213cda;
  color: white;
  font: 500 13px var(--numbers);
  white-space: nowrap;
  pointer-events: none;
}

.selection-dimensions.inside-box {
  top: 3px;
  bottom: auto;
}

.capture-instructions,
.capture-toast {
  position: absolute;
  z-index: 5;
  top: 12px;
  left: 50%;
  display: flex;
  width: max-content;
  max-width: calc(100% - 26px);
  gap: 8px;
  align-items: center;
  padding: 8px 12px;
  border: 1px solid var(--paper-edge);
  border-radius: 9px;
  background: var(--paper-bright);
  box-shadow: 0 3px 12px #25142d4d;
  font-size: 13px;
  transform: translateX(-50%);
}

.capture-instructions {
  pointer-events: none;
}
</style>
