<script setup vapor lang="ts">
import type { UnlistenFn } from '@tauri-apps/api/event'
import type { Capabilities, CaptureSnapshot, ImageRef, Point, Rect } from '../toolbox/toolboxApi'
import type { ScrollAxis } from './captureMedia'
import type { DragSample } from './selectionSnap'
import { getCurrentWindow } from '@tauri-apps/api/window'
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
import { snapCaptureDrag, windowAt } from './selectionSnap'
import { useWheelSteps } from './useAnnotationSizing'
import { useCaptureMedia } from './useCaptureMedia'
import type { LocalImagePreview } from './previewElement'
import { decodePngPreview, usePngPreview } from './usePngPreview'

interface SelectionDrag {
  pointerId: number
  start: Point
  native: boolean
  snap: boolean
  dragged: boolean
}

interface SelectionPreview {
  sessionId: string
  revision: number
  drag: DragSample | null
}

const monitorMatch = /^capture-(\d+)$/.exec(getCurrentWindow().label)
const monitorId = monitorMatch ? `monitor-${monitorMatch[1]}` : ''
const previewRetryDelays = [120, 240, 480, 800, 1_200]
const snapshot = shallowRef<CaptureSnapshot | null>(null)
const capabilities = shallowRef<Capabilities | null>(null)
const capabilityError = ref('')
const connectionError = ref('')
const selection = shallowRef<Rect | null>(null)
const localDrag = shallowRef<DragSample | null>(null)
const sharedDrag = shallowRef<DragSample | null>(null)
const hoveredWindow = shallowRef<Rect | null>(null)
const selectionStrokeWidth = ref(2)
const readWheel = useWheelSteps()
const editedImage = shallowRef<ImageRef | null>(null)
const localPreview = shallowRef<LocalImagePreview | null>(null)
const frozenImage = useTemplateRef<HTMLImageElement>('frozen')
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
  snapshot.value?.monitors.find((display) => display.monitorId === monitorId),
)
const previewTarget = computed(() => {
  const current = snapshot.value
  if (!current || !monitor.value) return ''
  if (current.state !== 'selecting' && current.state !== 'editing') return ''
  return `${current.sessionId}:${current.topologyEpoch}`
})
const recordingOnly = computed(() => snapshot.value?.purpose === 'recording')
const collageCapture = computed(() => snapshot.value?.purpose === 'collage')
const canSelect = computed(() => snapshot.value?.state === 'selecting' && Boolean(monitor.value))
const showEditor = computed(() => snapshot.value?.editorMonitorId === monitorId)
const passiveEditor = computed(() => snapshot.value?.state === 'editing' && !showEditor.value)
const hostBounds = computed(() => {
  const current = snapshot.value
  if (current?.state === 'editing' && showEditor.value && current.editorBoundsPx)
    return current.editorBoundsPx
  return monitor.value?.boundsPx
})

function project(rect: Rect | null | undefined) {
  return rect && hostBounds.value ? screenToClient(rect, hostBounds.value, viewport.value) : null
}

function rectangleStyle(rect: Rect) {
  return {
    left: `${rect.x}px`,
    top: `${rect.y}px`,
    width: `${rect.width}px`,
    height: `${rect.height}px`,
  }
}

function dragPreview(sample: DragSample, snap: boolean) {
  const current = snapshot.value
  return snap && current
    ? snapCaptureDrag(sample, current.snapWindows, current.monitors)
    : { rect: rectBetween(sample.start, sample.point), guides: [] }
}

const activePreview = computed(() => {
  if (sharedDrag.value) return dragPreview(sharedDrag.value, true)
  if (localDrag.value) return dragPreview(localDrag.value, drag.value?.snap === true)
  return null
})
const dragSelection = computed(
  () => selection.value ?? activePreview.value?.rect ?? hoveredWindow.value,
)
const displayRect = computed(() => {
  const chosen =
    snapshot.value?.state === 'editing' ? snapshot.value.selection : dragSelection.value
  return project(chosen)
})
const workArea = computed(() => project(monitor.value?.workAreaPx))
const frozenStyle = computed(() => {
  const bounds = project(monitor.value?.boundsPx)
  return bounds ? rectangleStyle(bounds) : undefined
})
const preserveAnchor = computed(() => {
  const chosen = snapshot.value?.selection
  const image = editedImage.value
  return Boolean(
    chosen && image && image.widthPx === chosen.width && image.heightPx === chosen.height,
  )
})
const editorAnchor = computed(() => {
  const anchor = displayRect.value
  const chosen = snapshot.value?.selection
  const image = editedImage.value
  const space = workArea.value
  if (!anchor || !chosen || !image || !space || preserveAnchor.value) return anchor
  return fitCaptureImage(
    { width: image.widthPx, height: image.heightPx },
    anchor,
    space,
    Math.min(anchor.width / chosen.width, anchor.height / chosen.height),
  )
})
const selectionStyle = computed(() => {
  const rect = displayRect.value
  return rect ? rectangleStyle(rect) : undefined
})
const maskPanels = computed(() => {
  // The editor shades the area inside its native window. The other overlays cover the rest.
  const rect = passiveEditor.value ? project(snapshot.value?.editorBoundsPx) : displayRect.value
  if (!rect) return null
  const width = viewport.value.width
  const height = viewport.value.height
  const left = clamp(rect.x, 0, width)
  const top = clamp(rect.y, 0, height)
  const right = clamp(rect.x + rect.width, 0, width)
  const bottom = clamp(rect.y + rect.height, 0, height)
  const innerHeight = bottom - top
  return {
    top: { left: '0px', top: '0px', width: `${width}px`, height: `${top}px` },
    left: { left: '0px', top: `${top}px`, width: `${left}px`, height: `${innerHeight}px` },
    right: {
      left: `${right}px`,
      top: `${top}px`,
      width: `${width - right}px`,
      height: `${innerHeight}px`,
    },
    bottom: {
      left: '0px',
      top: `${bottom}px`,
      width: `${width}px`,
      height: `${height - bottom}px`,
    },
  }
})
const selectionLabel = computed(() => {
  const rect = dragSelection.value
  if (!rect?.width || !rect.height) return ''
  const size = `${rect.width} × ${rect.height}`
  return hoveredWindow.value && !activePreview.value && !selection.value
    ? `单击截取窗口 · ${size}`
    : size
})
const guides = computed(() => {
  const indicators: { vertical: boolean; style: ReturnType<typeof rectangleStyle> }[] = []
  for (const guide of activePreview.value?.guides ?? []) {
    const line = project(guide)
    if (!line) continue
    const vertical = line.width === 0
    const position = vertical ? line.x : line.y
    const limit = vertical ? viewport.value.width : viewport.value.height
    if (position < 0 || position > limit) continue

    const inset = Math.min(position, Math.max(0, limit - 1))
    const rect = vertical ? { ...line, x: inset, width: 1 } : { ...line, y: inset, height: 1 }
    indicators.push({ vertical, style: rectangleStyle(rect) })
  }
  return indicators
})
const dimensionsInside = computed(() => (displayRect.value?.y ?? 0) < 27)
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
const showStatus = computed(
  () => Boolean(status.value) && Boolean(snapshot.value && activeCapture(snapshot.value)),
)

let mounted = false
let unlisten: UnlistenFn | undefined
let unlistenSelection: UnlistenFn | undefined
let previewRevision = 0
let readySession = ''
let dragFrame = 0
let queuedDrag: DragSample | null = null

function clearDragFrame() {
  if (dragFrame) {
    window.cancelAnimationFrame(dragFrame)
    dragFrame = 0
  }
  queuedDrag = null
}

function resetSession() {
  media.reset()
  replacePreview()
  previewRevision++
  readySession = ''
  clearDragFrame()
  selection.value = null
  localDrag.value = null
  sharedDrag.value = null
  hoveredWindow.value = null
  editedImage.value = null
  localPreview.value = null
  drag.value = null
  submitting.value = false
  pending.value = null
  error.value = ''
}

function accept(next: CaptureSnapshot) {
  if (!mounted) return
  const current = snapshot.value
  if (current) {
    if (next.topologyEpoch < current.topologyEpoch) return
    if (next.topologyEpoch === current.topologyEpoch) {
      if (next.sessionId !== current.sessionId || next.revision <= current.revision) return
    } else {
      resetSession()
    }
  }
  snapshot.value = next
  sharedDrag.value = null
  hoveredWindow.value = null
  if (next.state !== 'selecting') {
    clearDragFrame()
    drag.value = null
    localDrag.value = null
  }
  if (!activeCapture(next)) {
    media.reset()
    replacePreview()
    previewRevision++
    readySession = ''
    selection.value = null
    editedImage.value = null
    localPreview.value = null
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

function acceptSelection(next: SelectionPreview) {
  const current = snapshot.value
  if (
    mounted &&
    !pending.value &&
    current?.state === 'selecting' &&
    current.sessionId === next.sessionId &&
    current.revision === next.revision
  ) {
    sharedDrag.value = next.drag
    if (drag.value?.native && next.drag) localDrag.value = next.drag
  }
}

async function getSnapshot() {
  const next = await toolboxRequest<CaptureSnapshot | null>('capture_overlay_get')
  if (next) accept(next)
}

async function announceReady(sequence: number, sessionId: string) {
  await nextTick()
  const current = snapshot.value
  if (
    !mounted ||
    sequence !== previewRevision ||
    !current ||
    current.sessionId !== sessionId ||
    !activeCapture(current) ||
    current.state === 'preparing' ||
    mediaMode.value ||
    readySession === sessionId
  )
    return
  readySession = sessionId
  try {
    await toolboxRequest<void>('capture_selection_ready', {
      sessionId,
      expectedRevision: current.revision,
    })
  } catch {
    if (readySession === sessionId) readySession = ''
  }
}

async function loadPreview() {
  const initial = snapshot.value
  const display = monitor.value
  if (!initial || !display) return
  const sessionId = initial.sessionId
  const sequence = ++previewRevision
  const current = () =>
    mounted &&
    sequence === previewRevision &&
    snapshot.value?.sessionId === sessionId &&
    activeCapture(snapshot.value)
  let attempts = 0
  while (current()) {
    try {
      const url = await readCaptureUrl(
        sessionId,
        display.monitorId,
        Math.max(display.previewWidthPx, display.previewHeightPx),
      )
      if (!current()) {
        URL.revokeObjectURL(url)
        return
      }
      try {
        await decodePngPreview(url)
      } catch (failure) {
        if (current()) error.value = toolboxError(failure, '无法读取冻结画面。')
        break
      }
      if (!current()) {
        URL.revokeObjectURL(url)
        return
      }
      replacePreview(url, true)
      break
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
        break
      }
      attempts++
      await new Promise<void>((resolve) => window.setTimeout(resolve, delay))
    }
  }
  if (current()) await announceReady(sequence, sessionId)
}

watch(previewTarget, (target, previous) => {
  if (target && target !== previous) void loadPreview()
})

function screenPoint(event: PointerEvent) {
  if (!monitor.value) return null
  return clientToScreen(
    { x: event.clientX, y: event.clientY },
    monitor.value.boundsPx,
    viewport.value,
  )
}

function updateHover(event: PointerEvent) {
  if (
    event.pointerType !== 'mouse' ||
    event.buttons ||
    !canSelect.value ||
    recordingOnly.value ||
    submitting.value ||
    pending.value ||
    sharedDrag.value
  )
    return
  const point = screenPoint(event)
  const current = snapshot.value
  hoveredWindow.value = point && current ? (windowAt(point, current.snapWindows) ?? null) : null
}

function beginDrag(event: PointerEvent) {
  const current = snapshot.value
  if (
    !current ||
    !canSelect.value ||
    submitting.value ||
    pending.value ||
    drag.value ||
    sharedDrag.value ||
    event.button !== 0
  )
    return
  const start = screenPoint(event)
  if (!start) return
  error.value = ''
  if (mediaError.value) media.reset()
  clearDragFrame()
  hoveredWindow.value = null
  const snap = event.pointerType === 'mouse' && !recordingOnly.value
  const gesture: SelectionDrag = {
    pointerId: event.pointerId,
    start,
    native: snap && current.monitors.length > 1,
    snap,
    dragged: false,
  }
  drag.value = gesture
  selection.value = null
  localDrag.value = { start, point: start, dragged: false }
  if (gesture.native) {
    void trackSelection(gesture, current)
  } else {
    const surface = event.currentTarget as HTMLElement
    surface.setPointerCapture(event.pointerId)
  }
  event.preventDefault()
}

async function trackSelection(gesture: SelectionDrag, current: CaptureSnapshot) {
  try {
    const sample = await toolboxRequest<DragSample>('capture_track_selection', {
      sessionId: current.sessionId,
      expectedRevision: current.revision,
      start: gesture.start,
    })
    if (mounted && drag.value === gesture) finishDrag(dragPreview(sample, gesture.snap).rect)
  } catch (failure) {
    if (!mounted || drag.value !== gesture) return
    discardDrag()
    error.value = toolboxError(failure, '无法使用当前选区，请重新框选。')
  }
}

function flushDragFrame() {
  dragFrame = 0
  if (drag.value && queuedDrag) localDrag.value = queuedDrag
  queuedDrag = null
}

function sampleDrag(gesture: SelectionDrag, point: Point): DragSample {
  const { start } = gesture
  const scale = monitor.value?.scaleFactor ?? 1
  gesture.dragged ||= Math.hypot(point.x - start.x, point.y - start.y) >= 3 * scale
  return { start, point, dragged: gesture.dragged }
}

function updateDrag(event: PointerEvent) {
  const current = drag.value
  if (!current) {
    updateHover(event)
    return
  }
  if (current.native || current.pointerId !== event.pointerId) return
  const point = screenPoint(event)
  if (!point) return
  queuedDrag = sampleDrag(current, point)
  if (!dragFrame) dragFrame = window.requestAnimationFrame(flushDragFrame)
}

function resizeSelectionStroke(event: WheelEvent) {
  const rectangle = dragSelection.value
  if (!drag.value || !rectangle?.width || !rectangle.height) return
  const direction = readWheel(event, 'captureSelectionStroke')
  if (direction) selectionStrokeWidth.value = clamp(selectionStrokeWidth.value + direction, 1, 8)
}

function cropFrozen(rectangle: Rect) {
  const source = frozenImage.value
  const display = monitor.value
  if (!source?.naturalWidth || !source.naturalHeight || !display) return null
  const bounds = display.boundsPx
  if (
    rectangle.x < bounds.x ||
    rectangle.y < bounds.y ||
    rectangle.x + rectangle.width > bounds.x + bounds.width ||
    rectangle.y + rectangle.height > bounds.y + bounds.height
  )
    return null
  const scaleX = source.naturalWidth / bounds.width
  const scaleY = source.naturalHeight / bounds.height
  const x = Math.round((rectangle.x - bounds.x) * scaleX)
  const y = Math.round((rectangle.y - bounds.y) * scaleY)
  const width = Math.round(rectangle.width * scaleX)
  const height = Math.round(rectangle.height * scaleY)
  const sx = Math.max(0, Math.min(x, source.naturalWidth - 1))
  const sy = Math.max(0, Math.min(y, source.naturalHeight - 1))
  const sw = Math.min(width, source.naturalWidth - sx)
  const sh = Math.min(height, source.naturalHeight - sy)
  if (sw <= 0 || sh <= 0) return null
  const canvas = document.createElement('canvas')
  canvas.width = sw
  canvas.height = sh
  const context = canvas.getContext('2d')
  if (!context) return null
  context.drawImage(source, sx, sy, sw, sh, 0, 0, sw, sh)
  return canvas
}

function endDrag(event: PointerEvent) {
  const current = drag.value
  if (!current || current.native || current.pointerId !== event.pointerId) return
  const point = screenPoint(event)
  const sample = point ? sampleDrag(current, point) : (queuedDrag ?? localDrag.value)
  finishDrag(sample && dragPreview(sample, current.snap).rect)
}

function finishDrag(rectangle: Rect | null) {
  discardDrag()
  if (!rectangle?.width || !rectangle.height) return
  selection.value = rectangle
  const local = recordingOnly.value ? null : cropFrozen(rectangle)
  void submitSelection(rectangle, local)
}

function discardDrag(event?: PointerEvent) {
  const current = drag.value
  if (event && (!current || current.native || current.pointerId !== event.pointerId)) return
  clearDragFrame()
  drag.value = null
  selection.value = null
  localDrag.value = null
  sharedDrag.value = null
  hoveredWindow.value = null
}

async function submitSelection(rectangle: Rect, localCrop: HTMLCanvasElement | null = null) {
  const current = snapshot.value
  if (!canSelect.value || !current || submitting.value || pending.value) return
  const sessionId = current.sessionId
  const purpose = current.purpose
  submitting.value = true
  try {
    if (purpose === 'recording') {
      const updated = await toolboxRequest<CaptureSnapshot>('capture_update', {
        sessionId,
        expectedRevision: current.revision,
        topologyEpoch: current.topologyEpoch,
        selection: rectangle,
      })
      accept(updated)
      if (
        !mounted ||
        pending.value ||
        snapshot.value?.state !== 'selecting' ||
        snapshot.value.sessionId !== sessionId
      )
        return
      if (snapshot.value.revision !== updated.revision) throw new Error('选区已变化，请重新框选。')
      await media.prepareRecording()
      if (mediaSession.value?.kind === 'recording') selection.value = null
      return
    }
    const updated = await toolboxRequest<CaptureSnapshot>('capture_commit', {
      sessionId,
      expectedRevision: current.revision,
      topologyEpoch: current.topologyEpoch,
      selection: rectangle,
    })
    const image = updated.state === 'editing' ? updated.image : null
    const pendingPreview: LocalImagePreview | null =
      image && localCrop && image.widthPx === localCrop.width && image.heightPx === localCrop.height
        ? { image, element: localCrop }
        : null
    localPreview.value = pendingPreview
    accept(updated)
    if (pendingPreview) {
      await nextTick()
      if (localPreview.value === pendingPreview) localPreview.value = null
    }
  } catch (failure) {
    localPreview.value = null
    if (
      mounted &&
      !pending.value &&
      snapshot.value?.state === 'selecting' &&
      snapshot.value.sessionId === sessionId
    ) {
      selection.value = null
      error.value = toolboxError(failure, '无法使用当前选区，请重新框选。')
      await getSnapshot().catch(() => undefined)
    }
  } finally {
    if (mounted) submitting.value = false
  }
}

function onEdited(image: ImageRef) {
  editedImage.value = image
  localPreview.value = null
}

async function finish(image: ImageRef, destination: 'workspace' | 'collage' = 'workspace') {
  const current = snapshot.value
  if (pending.value || mediaMode.value || mediaAction.value || current?.state !== 'editing') return
  const sessionId = current.sessionId
  pending.value = 'finish'
  error.value = ''
  try {
    accept(
      await toolboxRequest<CaptureSnapshot>('capture_finish', {
        sessionId,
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
  const current = snapshot.value
  const preparingRecording = mediaAction.value === 'prepare-recording' && !mediaSession.value
  if (
    !current ||
    pending.value ||
    (!preparingRecording && (mediaMode.value || mediaAction.value)) ||
    !activeCapture(current)
  )
    return
  const sessionId = current.sessionId
  pending.value = current.state === 'editing' ? 'cancel' : 'cancel-selection'
  discardDrag()
  error.value = ''
  try {
    accept(await toolboxRequest<CaptureSnapshot>('capture_cancel', { sessionId }))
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
    const detachSelection = await toolboxListen<SelectionPreview>(
      'toolbox-capture-selection',
      acceptSelection,
    )
    if (mounted) unlistenSelection = detachSelection
    else detachSelection()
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
  if (snapshot.value?.state === 'editing' && showEditor.value) return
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
  clearDragFrame()
  window.removeEventListener('resize', resize)
  window.removeEventListener('keydown', handleKey)
  unlisten?.()
  unlistenSelection?.()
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
      <img
        v-if="preview"
        ref="frozen"
        class="capture-frozen"
        :src="preview"
        :style="frozenStyle"
        alt=""
        draggable="false"
      />
      <div
        v-if="(preview && canSelect) || passiveEditor"
        class="capture-selection"
        :class="{ 'is-passive': passiveEditor }"
        @pointerenter="updateHover"
        @pointerleave="hoveredWindow = null"
        @pointerdown="beginDrag"
        @pointermove="updateDrag"
        @pointerup="endDrag"
        @pointercancel="discardDrag"
        @lostpointercapture="discardDrag"
        @wheel="resizeSelectionStroke"
      >
        <template v-if="maskPanels">
          <div class="selection-mask" :style="maskPanels.top" />
          <div class="selection-mask" :style="maskPanels.left" />
          <div class="selection-mask" :style="maskPanels.right" />
          <div class="selection-mask" :style="maskPanels.bottom" />
          <div v-if="canSelect" class="selection-box" :style="selectionStyle">
            <span
              v-if="selectionLabel"
              class="selection-dimensions"
              :class="{ 'inside-box': dimensionsInside }"
            >
              {{ selectionLabel }}
            </span>
          </div>
          <div
            v-for="guide in guides"
            :key="guide.vertical ? 'vertical' : 'horizontal'"
            class="selection-guide"
            :class="{ 'is-vertical': guide.vertical }"
            :style="guide.style"
          />
        </template>
        <template v-else>
          <div class="capture-dim" />
          <template v-if="canSelect">
            <span v-if="recordingOnly" class="capture-instructions">
              拖动框选录屏区域，松手后点击「开始录制」 · Esc 取消
            </span>
            <span v-else-if="collageCapture" class="capture-instructions">
              单击截取窗口或拖动框选 · 松手后可加入拼图 · Esc 取消
            </span>
            <span v-else class="capture-instructions">
              单击截取窗口 · 拖动框选 · 按住左键滚轮调边框粗细 · Esc 取消
            </span>
          </template>
        </template>
      </div>

      <ImageEditor
        v-if="
          snapshot?.state === 'editing' &&
          pending !== 'cancel-selection' &&
          editedImage &&
          editorAnchor &&
          workArea &&
          showEditor
        "
        :image="editedImage"
        :anchor="editorAnchor"
        :work-area="workArea"
        :preserve-anchor="preserveAnchor"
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
        :local-preview="localPreview"
        @edit="onEdited"
        @finish="finish"
        @collage="finish($event, 'collage')"
        @close="cancel"
        @longshot="startLongshot"
        @record="prepareRecording"
      />

      <div v-if="showStatus" class="capture-toast" role="status">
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
  background: transparent;
  user-select: none;
}

.capture-overlay.is-live {
  display: grid;
  background: var(--paper-bright);
}

.capture-overlay.is-live:not(.is-longshot) {
  grid-template: minmax(0, 1fr) / minmax(0, 1fr);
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

.capture-selection.is-passive {
  pointer-events: none;
}

.capture-dim {
  position: absolute;
  inset: 0;
  background: #1c12244f;
  pointer-events: none;
}

.selection-mask {
  position: absolute;
  background: #19142d8a;
  pointer-events: none;
}

.is-passive .capture-dim {
  background: #19142d8a;
}

.selection-guide {
  position: absolute;
  border-top: 1px dashed var(--selection);
  pointer-events: none;
}

.selection-guide.is-vertical {
  border-top: 0;
  border-left: 1px dashed var(--selection);
}

.selection-box {
  position: absolute;
  box-shadow: inset 0 0 0 var(--selection-stroke-width) var(--selection);
  pointer-events: none;
}

.is-recording-selection .selection-box {
  box-shadow:
    inset 0 0 0 var(--selection-stroke-width) #ff8c76,
    inset 0 0 0 calc(var(--selection-stroke-width) + 1px) #6d1828;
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
