<script setup vapor lang="ts">
import type { UnlistenFn } from '@tauri-apps/api/event'
import type { Capabilities, CaptureSnapshot, ImageRef, Point, Rect } from '../toolbox/toolboxApi'
import type { ScrollAxis } from './captureMedia'
import { computed, onMounted, onUnmounted, ref, shallowRef, watch } from 'vue'
import {
  activeCapture,
  readCaptureUrl,
  toolboxError,
  toolboxListen,
  toolboxRequest,
} from '../toolbox/toolboxApi'
import CaptureMediaControls from './CaptureMediaControls.vue'
import { clamp, clientToScreen, fitCaptureImage, rectBetween, screenToClient } from './geometry'
import ImageEditor from './ImageEditor.vue'
import { useWheelSteps } from './useAnnotationSizing'
import { useCaptureMedia } from './useCaptureMedia'
import { usePngPreview } from './usePngPreview'

interface SelectionDrag {
  pointerId: number
  start: Point
}

const props = defineProps<{ sessionId: string; monitorId: string }>()
const previewRetryDelays = [120, 240, 480, 800, 1_200]
const snapshot = shallowRef<CaptureSnapshot | null>(null)
const capabilities = shallowRef<Capabilities | null>(null)
const capabilityError = ref('')
const connectionError = ref('')
const selection = shallowRef<Rect | null>(null)
const selectionStrokeWidth = ref(2)
const readWheel = useWheelSteps()
const editedImage = shallowRef<ImageRef | null>(null)
const drag = shallowRef<SelectionDrag | null>(null)
const { url: preview, replace: replacePreview } = usePngPreview()
const submitting = ref(false)
const pending = ref<'finish' | 'cancel' | 'cancel-selection' | null>(null)
const error = ref('')
const media = useCaptureMedia({
  capture: () => snapshot.value,
  acceptCapture: accept,
  syncCapture: getSnapshot,
})
const {
  mode: mediaMode,
  session: mediaSession,
  action: mediaAction,
  axis: scrollAxis,
  error: mediaError,
  pollError: mediaPollError,
  notice: mediaNotice,
} = media
const longshotUnavailable = computed(() => {
  const available = capabilities.value
  if (!available) return capabilityError.value || '正在检测长截图能力。'
  return (
    available.disabledReasons.longshot ||
    (available.captureModes.includes('region') ? '' : '此平台不支持长截图。')
  )
})
const viewport = shallowRef({ width: window.innerWidth, height: window.innerHeight })
const monitor = computed(() =>
  snapshot.value?.monitors.find((display) => display.monitorId === props.monitorId),
)
const recordingOnly = computed(() => snapshot.value?.purpose === 'recording')
const collageCapture = computed(() => snapshot.value?.purpose === 'collage')
const canSelect = computed(() => snapshot.value?.state === 'selecting' && Boolean(monitor.value))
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
const editorAnchor = computed(() => {
  const anchor = displayRect.value
  const chosen = snapshot.value?.selection
  const image = editedImage.value
  const space = workArea.value
  if (!anchor || !chosen || !image || !space) return anchor
  if (image.widthPx === chosen.width && image.heightPx === chosen.height) return anchor
  return fitCaptureImage(
    { width: image.widthPx, height: image.heightPx },
    anchor,
    space,
    Math.min(anchor.width / chosen.width, anchor.height / chosen.height),
  )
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
const status = computed(() => {
  if (error.value) return error.value
  if (mediaError.value) return mediaError.value
  if (!snapshot.value && connectionError.value) return connectionError.value
  if (pending.value === 'cancel-selection') return '正在关闭选区…'
  if (canSelect.value) {
    if (!submitting.value) return ''
    return recordingOnly.value ? '正在锁定录屏选区…' : '正在生成截图…'
  }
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
  if (!activeCapture(next)) {
    media.reset()
    replacePreview()
  }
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
  canSelect,
  (ready) => {
    const current = snapshot.value
    if (!ready || !mounted || mediaMode.value || pending.value || current?.state !== 'selecting')
      return
    void toolboxRequest<void>('capture_selection_ready', {
      sessionId: props.sessionId,
      expectedRevision: current.revision,
    }).catch(() => undefined)
  },
  { flush: 'post' },
)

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

function beginDrag(event: PointerEvent) {
  if (!canSelect.value || submitting.value || pending.value || drag.value || event.button !== 0)
    return
  const start = screenPoint(event)
  if (!start) return
  error.value = ''
  if (mediaError.value) media.reset()
  drag.value = { pointerId: event.pointerId, start }
  selection.value = rectBetween(start, start)
  const surface = event.currentTarget as HTMLElement
  surface.setPointerCapture(event.pointerId)
  event.preventDefault()
}

function updateDrag(event: PointerEvent) {
  const current = drag.value
  if (!current || current.pointerId !== event.pointerId) return
  const point = screenPoint(event)
  if (point) selection.value = rectBetween(current.start, point)
}

function resizeSelectionStroke(event: WheelEvent) {
  const rectangle = selection.value
  if (!drag.value || !rectangle?.width || !rectangle.height) return
  const direction = readWheel(event, 'captureSelectionStroke')
  if (direction) selectionStrokeWidth.value = clamp(selectionStrokeWidth.value + direction, 1, 8)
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
    if (current.purpose === 'recording') {
      await media.prepareRecording()
      if (mediaSession.value?.kind === 'recording') selection.value = null
      return
    }
    accept(
      await toolboxRequest<CaptureSnapshot>('capture_commit', {
        sessionId: props.sessionId,
        expectedRevision: updated.revision,
      }),
    )
  } catch (failure) {
    if (mounted && !pending.value && snapshot.value?.state === 'selecting') {
      selection.value = null
      error.value = toolboxError(failure, '无法使用当前选区，请重新框选。')
      await getSnapshot().catch(() => undefined)
    }
  } finally {
    if (mounted) submitting.value = false
  }
}

async function finish(image: ImageRef, destination: 'workspace' | 'collage' = 'workspace') {
  const current = snapshot.value
  if (pending.value || mediaMode.value || mediaAction.value || current?.state !== 'editing') return
  pending.value = 'finish'
  error.value = ''
  try {
    accept(
      await toolboxRequest<CaptureSnapshot>('capture_finish', {
        sessionId: props.sessionId,
        expectedRevision: current.revision,
        image,
        destination,
      }),
    )
  } catch (failure) {
    if (mounted) error.value = toolboxError(failure, '无法结束截图，请重试。')
    await getSnapshot().catch(() => undefined)
  } finally {
    if (mounted) pending.value = null
  }
}

async function cancel() {
  const preparingRecording = mediaAction.value === 'prepare-recording' && !mediaSession.value
  if (
    pending.value ||
    (!preparingRecording && (mediaMode.value || mediaAction.value)) ||
    (snapshot.value && !activeCapture(snapshot.value))
  )
    return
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
  const reportFailure = (failure: unknown) => {
    if (mounted && !snapshot.value)
      connectionError.value = toolboxError(failure, '未能连接截图窗口。')
  }
  const refresh = () => getSnapshot().catch(reportFailure)
  void refresh()
  try {
    const detach = await toolboxListen<CaptureSnapshot>('toolbox-capture-changed', accept)
    if (!mounted) {
      detach()
      return
    }
    unlisten = detach
  } catch (failure) {
    reportFailure(failure)
  } finally {
    if (mounted) await refresh()
  }
}

function resize() {
  viewport.value = { width: window.innerWidth, height: window.innerHeight }
}

function startLongshot(axis: ScrollAxis) {
  if (pending.value || longshotUnavailable.value) return
  error.value = ''
  void media.startLongshot(axis)
}

async function loadCapabilities() {
  try {
    const result = await toolboxRequest<Capabilities>('capabilities')
    if (mounted) capabilities.value = result
  } catch (failure) {
    if (mounted) capabilityError.value = toolboxError(failure, '无法检测长截图能力。')
  }
}

function prepareRecording() {
  if (pending.value || mediaMode.value) return
  error.value = ''
  void media.prepareRecording()
}

function leaveMedia() {
  if (mediaAction.value === 'prepare-recording' && !mediaSession.value) void cancel()
  else void media.returnToEditor()
}

function handleKey(event: KeyboardEvent) {
  if (event.key !== 'Escape') return
  if (mediaMode.value) {
    event.preventDefault()
    if (mediaAction.value === 'prepare-recording' && !mediaSession.value) void cancel()
    else void media.returnOnEscape()
    return
  }
  if (snapshot.value?.state === 'editing' && onThisScreen.value) return
  event.preventDefault()
  void cancel()
}

onMounted(() => {
  mounted = true
  window.addEventListener('resize', resize)
  window.addEventListener('keydown', handleKey)
  void connect()
  void loadCapabilities()
})

onUnmounted(() => {
  mounted = false
  window.removeEventListener('resize', resize)
  window.removeEventListener('keydown', handleKey)
  unlisten?.()
})
</script>

<template>
  <main
    class="capture-overlay"
    :class="{
      'is-live': mediaMode,
      'is-longshot': mediaMode === 'longshot',
      'is-recording-selection': recordingOnly,
    }"
    :style="{ '--selection-stroke-width': `${selectionStrokeWidth}px` }"
    :aria-label="recordingOnly ? '桌面录屏选区' : '桌面区域截图'"
  >
    <CaptureMediaControls
      v-if="mediaMode"
      :mode="mediaMode"
      :session="mediaSession"
      :axis="scrollAxis"
      :selection="snapshot?.selection ?? null"
      :action="mediaAction"
      :error="mediaError"
      :poll-error="mediaPollError"
      :notice="mediaNotice"
      :gif-available="capabilities?.recordingFormats.includes('gif') ?? true"
      :recording-only="recordingOnly"
      @finish-longshot="media.finishLongshot"
      @start-recording="media.startRecording"
      @control="media.recordControl"
      @save="media.exportRecording"
      @back="leaveMedia"
      @retry="media.retry"
    />
    <template v-else>
      <img v-if="preview" class="capture-frozen" :src="preview" alt="" draggable="false" />
      <div
        v-if="canSelect"
        class="capture-selection"
        @pointerdown="beginDrag"
        @pointermove="updateDrag"
        @pointerup="endDrag"
        @pointercancel="discardDrag"
        @lostpointercapture="discardDrag"
        @wheel="resizeSelectionStroke"
      >
        <div v-if="selection && displayRect" class="selection-box" :style="selectionStyle">
          <span class="selection-dimensions" :class="{ 'inside-box': displayRect.y < 27 }">
            {{ selection.width }} × {{ selection.height }}
          </span>
        </div>
        <span v-else-if="recordingOnly" class="capture-instructions">
          拖动框选录屏区域，松手后点击「开始录制」 · Esc 取消
        </span>
        <span v-else-if="collageCapture" class="capture-instructions">
          拖动框选图片区域，松手后点击「加入拼图」 · Esc 取消
        </span>
        <span v-else class="capture-instructions">
          {{
            preview
              ? '拖动框选 · 按住左键滚轮调边框粗细 · 松手后编辑 · Esc 取消'
              : '正在读取桌面预览…'
          }}
        </span>
      </div>

      <ImageEditor
        v-if="
          snapshot?.state === 'editing' &&
          pending !== 'cancel-selection' &&
          editedImage &&
          editorAnchor &&
          workArea &&
          onThisScreen
        "
        :image="editedImage"
        :anchor="editorAnchor"
        :work-area="workArea"
        :languages="capabilities?.ocrLanguages"
        :ocr-unavailable="capabilities?.disabledReasons.ocr"
        :longshot-unavailable="longshotUnavailable"
        allow-collage
        :collage-capture="collageCapture"
        :png-supported="
          capabilities
            ? capabilities.imageFormats.some((format) => format.toLowerCase() === 'png')
            : true
        "
        :finishing="Boolean(pending || mediaAction)"
        @edit="editedImage = $event"
        @finish="finish"
        @collage="finish($event, 'collage')"
        @close="cancel"
        @longshot="startLongshot"
        @record="prepareRecording"
      />

      <div v-if="status" class="capture-toast" role="status">
        <span>{{ status }}</span>
        <button
          v-if="(error || mediaError) && (!snapshot || activeCapture(snapshot))"
          type="button"
          class="toolbox-button"
          :disabled="Boolean(pending)"
          @click="cancel"
        >
          {{ recordingOnly ? '取消录屏' : '取消截图' }}
        </button>
      </div>
    </template>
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

.capture-overlay.is-live {
  display: grid;
  background: var(--paper-bright);
}

.capture-overlay.is-live:not(.is-longshot) {
  grid-template: minmax(0, 1fr) / minmax(0, 1fr);
}

:global(body:has(.capture-overlay.is-live)) {
  min-width: 0;
  overflow: hidden;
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
  box-shadow:
    inset 0 0 0 var(--selection-stroke-width) var(--selection),
    0 0 0 200vmax #19142d8a;
  pointer-events: none;
}

.is-recording-selection .selection-box {
  box-shadow:
    inset 0 0 0 var(--selection-stroke-width) #ff8c76,
    inset 0 0 0 calc(var(--selection-stroke-width) + 1px) #6d1828,
    0 0 0 200vmax #19142d8a;
}

.selection-dimensions {
  position: absolute;
  bottom: calc(100% + 3px);
  left: 2px;
  padding: 2px 8px;
  border-radius: 7px;
  background: #2d213cda;
  color: white;
  font: 500 13px var(--numbers);
  white-space: nowrap;
  pointer-events: none;
}

.selection-dimensions.inside-box {
  top: 5px;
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
