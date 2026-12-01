<script setup vapor lang="ts">
import type { UnlistenFn } from '@tauri-apps/api/event'
import type { Capabilities, CaptureSnapshot, ImageRef, Point, Rect } from '../toolbox/toolboxApi'
import { computed, onMounted, onUnmounted, ref, shallowRef, useTemplateRef, watch } from 'vue'
import {
  activeCapture,
  readCaptureUrl,
  toolboxError,
  toolboxListen,
  toolboxRequest,
} from '../toolbox/toolboxApi'
import { clamp, clientToScreen, positionToolbar, rectBetween, screenToClient } from './geometry'
import ImageEditor from './ImageEditor.vue'
import { usePngPreview } from './usePngPreview'

type Handle = 'nw' | 'n' | 'ne' | 'e' | 'se' | 's' | 'sw' | 'w'

interface SelectionDrag {
  pointerId: number
  mode: 'new' | 'move' | Handle
  start: Point
  previous: Rect | null
}

const props = defineProps<{ sessionId: string; monitorId: string }>()
const handles: Handle[] = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w']
const previewRetryDelays = [120, 240, 480, 800, 1_200]
const snapshot = shallowRef<CaptureSnapshot | null>(null)
const capabilities = shallowRef<Capabilities | null>(null)
const selection = shallowRef<Rect | null>(null)
const editedImage = shallowRef<ImageRef | null>(null)
const drag = shallowRef<SelectionDrag | null>(null)
const { url: preview, replace: replacePreview } = usePngPreview()
const pending = ref<'confirm' | 'finish' | 'cancel' | null>(null)
const error = ref('')
const viewport = shallowRef({ width: window.innerWidth, height: window.innerHeight })
const confirmToolbar = useTemplateRef<HTMLElement>('confirm-toolbar')
const confirmSize = shallowRef({ width: 200, height: 45 })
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
const toolbarStyle = computed(() => {
  if (!displayRect.value || !workArea.value) return undefined
  const position = positionToolbar(displayRect.value, workArea.value, confirmSize.value)
  return { left: `${position.x}px`, top: `${position.y}px` }
})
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
const canConfirm = computed(
  () =>
    canSelect.value &&
    Boolean(selection.value?.width && selection.value.height) &&
    !pending.value &&
    !drag.value,
)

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

watch(
  confirmToolbar,
  (element, _previous, cleanup) => {
    if (!element) return
    const size = () => {
      confirmSize.value = { width: element.offsetWidth, height: element.offsetHeight }
    }
    size()
    const observer = new ResizeObserver(size)
    observer.observe(element)
    cleanup(() => observer.disconnect())
  },
  { flush: 'post' },
)

function screenPoint(event: PointerEvent) {
  if (!monitor.value) return null
  return clientToScreen(
    { x: event.clientX, y: event.clientY },
    monitor.value.boundsPx,
    viewport.value,
  )
}

function beginDrag(event: PointerEvent) {
  if (!canSelect.value || pending.value || drag.value || event.button !== 0) return
  const start = screenPoint(event)
  if (!start) return
  const target = event.target instanceof HTMLElement ? event.target : null
  const handle = target?.dataset.handle as Handle | undefined
  const mode = handle ?? (target?.closest('.selection-box') ? 'move' : 'new')
  drag.value = { pointerId: event.pointerId, mode, start, previous: selection.value }
  if (mode === 'new') selection.value = rectBetween(start, start)
  const surface = event.currentTarget as HTMLElement
  surface.setPointerCapture(event.pointerId)
  event.preventDefault()
}

function updateDrag(event: PointerEvent) {
  const current = drag.value
  const host = monitor.value?.boundsPx
  if (!current || current.pointerId !== event.pointerId || !host) return
  const point = screenPoint(event)
  if (!point) return
  const base = current.previous
  if (!base || current.mode === 'new') {
    selection.value = rectBetween(current.start, point)
    return
  }
  const changeX = point.x - current.start.x
  const changeY = point.y - current.start.y
  if (current.mode === 'move') {
    selection.value = {
      ...base,
      x: clamp(base.x + changeX, host.x, host.x + host.width - base.width),
      y: clamp(base.y + changeY, host.y, host.y + host.height - base.height),
    }
    return
  }
  const right = base.x + base.width
  const bottom = base.y + base.height
  const leftEdge = current.mode.includes('w') ? clamp(base.x + changeX, host.x, right - 1) : base.x
  const topEdge = current.mode.includes('n') ? clamp(base.y + changeY, host.y, bottom - 1) : base.y
  const rightEdge = current.mode.includes('e')
    ? clamp(right + changeX, base.x + 1, host.x + host.width)
    : right
  const bottomEdge = current.mode.includes('s')
    ? clamp(bottom + changeY, base.y + 1, host.y + host.height)
    : bottom
  selection.value = {
    x: leftEdge,
    y: topEdge,
    width: rightEdge - leftEdge,
    height: bottomEdge - topEdge,
  }
}

function endDrag(event: PointerEvent) {
  if (drag.value?.pointerId !== event.pointerId) return
  updateDrag(event)
  drag.value = null
  if (!selection.value?.width || !selection.value.height) selection.value = null
}

function discardDrag() {
  if (drag.value) {
    selection.value = drag.value.previous
    drag.value = null
  }
}

async function confirm() {
  const current = snapshot.value
  const rectangle = selection.value
  if (!canConfirm.value || !current || !rectangle) return
  pending.value = 'confirm'
  error.value = ''
  try {
    const updated = await toolboxRequest<CaptureSnapshot>('capture_update', {
      sessionId: props.sessionId,
      expectedRevision: current.revision,
      topologyEpoch: current.topologyEpoch,
      selection: rectangle,
    })
    accept(updated)
    if (!mounted || snapshot.value?.state !== 'selecting') return
    if (snapshot.value.revision !== updated.revision) throw new Error('选区已更新，请重新确认。')
    accept(
      await toolboxRequest<CaptureSnapshot>('capture_commit', {
        sessionId: props.sessionId,
        expectedRevision: updated.revision,
      }),
    )
  } catch (failure) {
    if (mounted) error.value = toolboxError(failure, '无法确认选区，请重新框选。')
    await getSnapshot().catch(() => undefined)
  } finally {
    if (mounted) pending.value = null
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
  pending.value = 'cancel'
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
  if (snapshot.value?.state === 'editing' && onThisScreen.value) return
  if (event.key === 'Escape') {
    event.preventDefault()
    void cancel()
  } else if (
    event.key === 'Enter' &&
    canConfirm.value &&
    !(event.target instanceof HTMLButtonElement)
  ) {
    event.preventDefault()
    void confirm()
  }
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
    >
      <div v-if="selection && displayRect" class="selection-box" :style="selectionStyle">
        <span class="selection-dimensions" :class="{ 'inside-box': displayRect.y < 27 }">
          {{ selection.width }} × {{ selection.height }}
        </span>
        <span
          v-for="handle in handles"
          :key="handle"
          class="selection-handle"
          :data-handle="handle"
          aria-hidden="true"
        />
      </div>
      <span v-else class="capture-instructions">拖动鼠标框选 · Esc 取消</span>
    </div>

    <div
      v-if="canSelect && selection?.width && selection.height && !drag"
      ref="confirm-toolbar"
      class="confirm-toolbar"
      :style="toolbarStyle"
    >
      <button type="button" class="toolbox-button" :disabled="Boolean(pending)" @click="cancel">
        取消
      </button>
      <button
        type="button"
        class="toolbox-button is-primary"
        :disabled="!canConfirm"
        @click="confirm"
      >
        {{ pending === 'confirm' ? '正在确认…' : '确认选区' }}
      </button>
    </div>

    <ImageEditor
      v-if="snapshot?.state === 'editing' && editedImage && displayRect && workArea && onThisScreen"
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

    <div
      v-if="error || (!canSelect && snapshot?.state !== 'editing')"
      class="capture-toast"
      role="status"
    >
      <span>{{
        error ||
        (snapshot?.state === 'finished' || snapshot?.state === 'cancelled'
          ? '正在关闭截图…'
          : '正在准备桌面选区…')
      }}</span>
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
  cursor: move;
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

.selection-handle {
  position: absolute;
  width: 11px;
  height: 11px;
  border: 1px solid var(--selection);
  border-radius: 50%;
  background: #fff;
  transform: translate(-50%, -50%);
}

.selection-handle[data-handle*='n'] {
  top: 0;
}
.selection-handle[data-handle*='s'] {
  top: 100%;
}
.selection-handle[data-handle*='w'] {
  left: 0;
}
.selection-handle[data-handle*='e'] {
  left: 100%;
}
.selection-handle[data-handle='n'],
.selection-handle[data-handle='s'] {
  left: 50%;
  cursor: ns-resize;
}
.selection-handle[data-handle='w'],
.selection-handle[data-handle='e'] {
  top: 50%;
  cursor: ew-resize;
}
.selection-handle[data-handle='nw'],
.selection-handle[data-handle='se'] {
  cursor: nwse-resize;
}
.selection-handle[data-handle='ne'],
.selection-handle[data-handle='sw'] {
  cursor: nesw-resize;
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

.confirm-toolbar {
  position: absolute;
  display: flex;
  gap: 6px;
  padding: 5px;
  border: 1px solid var(--paper-edge);
  border-radius: 9px;
  background: var(--paper-bright);
  box-shadow: 0 3px 12px #25142d4d;
}
</style>
