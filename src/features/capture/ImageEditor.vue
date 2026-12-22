<script setup vapor lang="ts">
import type {
  Annotation,
  EditChange,
  ImageRef,
  JobSnapshot,
  OcrResult,
  OcrWord,
  Point,
  Rect,
} from '../toolbox/toolboxApi'
import type { ScrollAxis } from './captureMedia'
import { computed, onMounted, onUnmounted, ref, shallowRef, useTemplateRef, watch } from 'vue'
import { readImageUrl, sameImage, toolboxError, toolboxRequest } from '../toolbox/toolboxApi'
import ToolboxIcon from '../toolbox/ToolboxIcon.vue'
import { annotationBounds, hitAnnotation, textAnnotationOrigin } from './annotationGeometry'
import AnnotationOptions from './AnnotationOptions.vue'
import AnnotationPreview from './AnnotationPreview.vue'
import AnnotationTextInput from './AnnotationTextInput.vue'
import CaptureSelectionActions from './CaptureSelectionActions.vue'
import { clientToImage, rectBetween } from './geometry'
import MosaicPreview from './MosaicPreview.vue'
import OcrPanel from './OcrPanel.vue'
import type { LocalImagePreview, PreviewElement } from './previewElement'
import { previewHeight, previewWidth } from './previewElement'
import { useAnnotationBackdrop } from './useAnnotationBackdrop'
import { useAnnotationSizing } from './useAnnotationSizing'
import { useEditorToolbarDrag } from './useEditorToolbarDrag'
import { useImageJob } from './useImageJob'
import { useImageViewport } from './useImageViewport'
import { decodePngPreview, usePngPreview } from './usePngPreview'
import { useZoomedImagePreview } from './useZoomedImagePreview'

type Tool = Exclude<Annotation['kind'], 'mosaicBrush'>
type OutputAction = 'copyImage' | 'saveImage'

interface Gesture {
  pointerId: number
  tool: Exclude<Annotation['kind'], 'text'>
  start: Point
  end: Point
  points: Point[]
}

interface SelectedAnnotation {
  index: number
  operation: Annotation
}

interface TextDraft {
  position: Point
  index: number | null
}

interface ImagePreview {
  image: ImageRef
  element: PreviewElement
  marks: Annotation[]
}

const props = withDefaults(
  defineProps<{
    image: ImageRef
    anchor?: Rect
    workArea?: Rect
    preserveAnchor?: boolean
    languages?: string[]
    ocrUnavailable?: string
    pngSupported?: boolean
    allowTranslation?: boolean
    allowCollage?: boolean
    collageCapture?: boolean
    finishing?: boolean
    longshotUnavailable?: string
    localPreview?: LocalImagePreview | null
  }>(),
  { languages: () => [], pngSupported: true, preserveAnchor: false },
)

const emit = defineEmits<{
  edit: [image: ImageRef]
  finish: [image: ImageRef]
  collage: [image: ImageRef]
  close: []
  longshot: [axis: ScrollAxis]
  record: []
  translate: [text: string]
}>()

const tools = [
  { id: 'rectangle', label: '矩形' },
  { id: 'arrow', label: '箭头' },
  { id: 'pen', label: '画笔' },
  { id: 'text', label: '文字' },
  { id: 'mosaic', label: '马赛克' },
] as const

const activeTool = ref<Tool | null>(null)
const spaceHeld = ref(false)
const color = ref('#7746c6')
const mosaicMode = ref<'brush' | 'rectangle'>('brush')
const { strokeWidth, fontSize, brushWidth, blockSize, adjustSize, readWheel } =
  useAnnotationSizing()
const { replace: replaceImageUrl } = usePngPreview()
const displayed = shallowRef<ImagePreview | null>(null)
const imageLayer = useTemplateRef<HTMLElement>('image-layer')
const editorStage = useTemplateRef<HTMLElement>('editor-stage')
const editorSurface = useTemplateRef<HTMLElement>('editor-surface')
const loading = ref(false)
const previewFailed = ref(false)
const previewAttempt = ref(0)
const editing = shallowRef<EditChange | null>(null)
const operation = ref<'ocr' | 'copyImage' | 'saveImage' | 'pin' | 'collage' | 'text' | null>(null)
const error = ref('')
const notice = ref('')
const gesture = shallowRef<Gesture | null>(null)
const annotations = computed(() => displayed.value?.marks ?? [])
const selectedIndex = ref<number | null>(null)
const {
  element: cleanImage,
  failed: backdropFailed,
  retry: retryBackdrop,
} = useAnnotationBackdrop(() => displayed.value?.image ?? null, selectedIndex)
const replacement = shallowRef<SelectedAnnotation | null>(null)
const selected = computed(() =>
  selectedIndex.value === null
    ? undefined
    : (replacement.value?.operation ?? annotations.value[selectedIndex.value]),
)
const selectedBounds = computed(() => selected.value && annotationBounds(selected.value))
const textDraft = shallowRef<TextDraft | null>(null)
const textValue = ref('')
const textComposing = ref(false)
const editingExistingText = computed(() => textDraft.value && textDraft.value.index !== null)
const waitingForText = computed(() => Boolean(editingExistingText.value && !cleanImage.value))
const showCleanImage = computed(() =>
  Boolean(cleanImage.value && (replacement.value || editingExistingText.value)),
)
const optionsTool = computed(() => {
  const tool = selected.value?.kind ?? activeTool.value
  return tool === 'mosaicBrush' ? 'mosaic' : tool
})
const toolbar = useTemplateRef<HTMLElement>('toolbar')
const toolbarSize = ref({ width: 0, height: 0 })
const viewport = useImageViewport({
  stage: () => editorStage.value,
  image: () => props.image,
  anchor: () => props.anchor,
  workArea: () => props.workArea,
  preserveAnchor: () => props.preserveAnchor,
  toolbarSize: () => toolbarSize.value,
})
const { imageRect, apertureStyle, surfaceStyle, adjusted, panning, restingToolbar } = viewport
const toolbarDrag = useEditorToolbarDrag(
  () => (props.anchor ? props.workArea : undefined),
  () => restingToolbar.value,
  () => toolbarSize.value,
)
const toolbarPosition = computed(() => {
  const style = toolbarDrag.style.value
  if (!style || !props.workArea) return undefined
  return { ...style, maxHeight: `${Math.max(1, Math.floor(props.workArea.height / 2))}px` }
})
const toolbarDragging = toolbarDrag.dragging
const ocrOpen = ref(false)
const ocrPosition = computed(() => {
  const area = props.workArea
  if (!props.preserveAnchor || !area) return undefined
  const margin = 12
  const width = Math.max(1, Math.min(360, area.width - margin * 2))
  return {
    left: `${area.x + area.width - margin - width}px`,
    top: `${area.y + margin}px`,
    right: 'auto',
    width: `${width}px`,
    maxHeight: `${Math.max(1, area.height - margin * 2)}px`,
  }
})
const ocrResult = shallowRef<OcrResult | null>(null)
const ocrError = ref('')
const highlights = shallowRef<OcrWord[]>([])
const job = useImageJob()
const jobPending = job.pending
const cancelling = job.cancelling
const cancelError = job.cancelError
const imageReady = computed(() => sameImage(displayed.value?.image ?? null, props.image))
const applying = computed(
  () => editing.value !== null || operation.value !== null || Boolean(props.finishing),
)
const busy = computed(() => loading.value || applying.value)
const stroke = computed(() => ({ color: `${color.value}FF`, widthPx: strokeWidth.value }))
const textPending = computed(() =>
  Boolean(
    textDraft.value && (waitingForText.value || textComposing.value || textValue.value.trim()),
  ),
)
const recordingDisabled = computed(
  () => applying.value || Boolean(gesture.value || replacement.value) || textPending.value,
)
const actionsDisabled = computed(
  () => recordingDisabled.value || loading.value || !imageReady.value,
)
const viewBox = computed(() => `0 0 ${props.image.widthPx} ${props.image.heightPx}`)
const draftRect = computed(() =>
  gesture.value?.tool === 'mosaic' ? rectBetween(gesture.value.start, gesture.value.end) : null,
)
const sizingKind = computed(() => {
  const tool = gesture.value?.tool ?? selected.value?.kind ?? activeTool.value
  return tool === 'mosaic' && mosaicMode.value === 'brush' ? 'mosaicBrush' : tool
})
const zoomLabel = computed(() => {
  const scale = (imageRect.value.width * window.devicePixelRatio) / props.image.widthPx
  return `${Math.max(1, Math.round(scale * 100))}%`
})
const previewMark = computed(() => {
  if (textDraft.value) return null
  if (showCleanImage.value && replacement.value) return replacement.value.operation
  if (editing.value?.kind === 'apply') return editing.value.operation
  return gesture.value && gestureAnnotation(gesture.value)
})
const vectorDraft = computed(() => {
  const mark = previewMark.value
  return mark && mark.kind !== 'mosaicBrush' && mark.kind !== 'mosaic' ? mark : null
})
const mosaicDraft = computed(() => {
  const mark = previewMark.value
  if (mark?.kind === 'mosaicBrush')
    return {
      kind: 'brush' as const,
      points: mark.points,
      widthPx: mark.widthPx,
      blockSizePx: mark.blockSizePx,
    }
  if (mark?.kind === 'mosaic')
    return { kind: 'rectangle' as const, bounds: mark.bounds, blockSizePx: mark.blockSizePx }
  return null
})
const previewSource = computed(() =>
  showCleanImage.value ? cleanImage.value : (displayed.value?.element ?? null),
)
const detailedPreview = useZoomedImagePreview(
  () => displayed.value,
  () => {
    const current = displayed.value
    if (!adjusted.value || !imageReady.value || !current) return false
    const { width, height } = imageRect.value
    const previewEdge = Math.max(previewWidth(current.element), previewHeight(current.element))
    const imageEdge = Math.max(current.image.widthPx, current.image.heightPx)
    return (
      previewEdge < imageEdge && Math.max(width, height) * window.devicePixelRatio > previewEdge
    )
  },
)
const displaySource = computed(() =>
  showCleanImage.value ? cleanImage.value : (detailedPreview.value ?? previewSource.value),
)

const activity = computed(() => {
  if (props.finishing) return '正在结束截图…'
  if (loading.value && !displayed.value) return '正在加载成图…'
  if (waitingForText.value) return '正在打开原文字…'
  if (operation.value === 'ocr') return '正在本地识字…'
  if (operation.value === 'copyImage') return '正在复制图片…'
  if (operation.value === 'saveImage') return '正在保存图片…'
  if (operation.value === 'pin') return '正在贴到桌面…'
  if (operation.value === 'collage') return '正在加入拼图…'
  if (operation.value === 'text') return '正在复制文字…'
  return ''
})

let mounted = false
let replacementTimer: number | undefined
let newSelection: { image: ImageRef; index: number } | undefined
let usedSpaceToPan = false

function isCurrent(image: ImageRef) {
  return mounted && sameImage(image, props.image)
}

watch(
  [() => props.image.assetId, () => props.image.revision, previewAttempt],
  async (identity, previous, cleanup) => {
    const image = props.image
    let unusedUrl = ''
    let outdated = false
    cleanup(() => {
      outdated = true
    })
    loading.value = true
    previewFailed.value = false
    if (identity[0] !== previous[0]) {
      if (newSelection && !sameImage(newSelection.image, image)) newSelection = undefined
      replaceImageUrl()
      displayed.value = null
      editing.value = null
      replacement.value = null
      clearTextDraft()
      selectedIndex.value = null
      toolbarDrag.reset()
    }
    gesture.value = null
    ocrResult.value = null
    ocrError.value = ''
    error.value = ''
    notice.value = ''
    highlights.value = []
    const local =
      props.localPreview && sameImage(props.localPreview.image, image) ? props.localPreview : null
    if (local) {
      displayed.value = { image, element: local.element, marks: [] }
      replacement.value = null
      editing.value = null
      clearTextDraft()
      loading.value = false
      updateSelectedOptions()
      return
    }
    try {
      const element = await readImageUrl(image, 'preview', 1920).then(decodePngPreview)
      unusedUrl = element.src
      if (outdated) return
      const marks = await toolboxRequest<Annotation[]>('image_annotations', { image })
      if (outdated) return
      replaceImageUrl(element.src)
      unusedUrl = ''
      displayed.value = { image, element, marks }
      if (newSelection && sameImage(newSelection.image, image)) {
        selectedIndex.value = marks[newSelection.index] ? newSelection.index : null
        newSelection = undefined
      } else if (
        editing.value?.kind !== 'replace' ||
        (selectedIndex.value !== null && !marks[selectedIndex.value])
      ) {
        selectedIndex.value = null
      }
    } catch (failure) {
      if (!outdated) {
        previewFailed.value = true
        error.value = toolboxError(failure, '无法读取最新成图，请重试。')
      }
    } finally {
      if (unusedUrl) replaceImageUrl(unusedUrl, false)
      if (!outdated) {
        replacement.value = null
        editing.value = null
        clearTextDraft()
        loading.value = false
        updateSelectedOptions()
      }
    }
  },
  { immediate: true },
)

watch(backdropFailed, (failed) => {
  if (!failed || !waitingForText.value) return
  clearTextDraft()
  error.value = '无法打开原文字，请重新点击这段文字重试。'
})

watch(
  [displaySource, imageLayer],
  ([source, layer]) => {
    if (source) layer?.replaceChildren(source)
    else layer?.replaceChildren()
  },
  { flush: 'post' },
)

watch(
  toolbar,
  (element, _old, cleanup) => {
    if (!element) return
    const measure = () => {
      toolbarSize.value = { width: element.offsetWidth, height: element.offsetHeight }
    }
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(element)
    cleanup(() => observer.disconnect())
  },
  { flush: 'post' },
)

function chooseTool(tool: Tool) {
  selectedIndex.value = null
  activeTool.value = activeTool.value === tool ? null : tool
  clearTextDraft()
  notice.value = ''
  error.value = ''
  if (activeTool.value) ocrOpen.value = false
}

function chooseSelection() {
  activeTool.value = null
  selectedIndex.value = null
  clearTextDraft()
  ocrOpen.value = false
  notice.value = ''
}

function beginToolbarDrag(event: PointerEvent) {
  const target = event.target
  if (
    !props.anchor ||
    !(target instanceof Element) ||
    target.closest('button, input, select, textarea, a, label, fieldset')
  )
    return
  toolbarDrag.begin(event)
}

function changeMosaicMode(mode: 'brush' | 'rectangle') {
  if (mosaicMode.value === mode) return
  selectedIndex.value = null
  mosaicMode.value = mode
}

function pickAnnotation(index: number) {
  const mark = annotations.value[index]
  selectedIndex.value = null
  if (!mark) {
    notice.value = ''
    return
  }
  viewport.keepPlacement()
  if (mark.kind === 'text') {
    color.value = mark.color.slice(0, 7)
    fontSize.value = mark.fontSizePx
  } else if (mark.kind === 'mosaic' || mark.kind === 'mosaicBrush') {
    mosaicMode.value = mark.kind === 'mosaic' ? 'rectangle' : 'brush'
    blockSize.value = mark.blockSizePx
    if (mark.kind === 'mosaicBrush') brushWidth.value = mark.widthPx
  } else {
    color.value = mark.stroke.color.slice(0, 7)
    strokeWidth.value = mark.stroke.widthPx
  }
  selectedIndex.value = index
  notice.value = ''
}

function queueReplacement(mark: Annotation) {
  const index = selectedIndex.value
  if (index === null) return
  replacement.value = { index, operation: mark }
  window.clearTimeout(replacementTimer)
  replacementTimer = window.setTimeout(() => {
    const change = replacement.value
    if (change) void apply({ kind: 'replace', ...change })
  }, 280)
}

function updateSelectedOptions() {
  const mark = selected.value
  if (!mark || textDraft.value || busy.value || !imageReady.value) return
  if (mark.kind === 'text') {
    if (color.value !== mark.color.slice(0, 7) || fontSize.value !== mark.fontSizePx)
      queueReplacement({
        ...mark,
        color: `${color.value}${mark.color.slice(7)}`,
        fontSizePx: fontSize.value,
      })
  } else if (mark.kind === 'mosaic') {
    if (blockSize.value !== mark.blockSizePx)
      queueReplacement({ ...mark, blockSizePx: blockSize.value })
  } else if (mark.kind === 'mosaicBrush') {
    if (blockSize.value !== mark.blockSizePx || brushWidth.value !== mark.widthPx)
      queueReplacement({ ...mark, blockSizePx: blockSize.value, widthPx: brushWidth.value })
  } else if (
    color.value !== mark.stroke.color.slice(0, 7) ||
    strokeWidth.value !== mark.stroke.widthPx
  ) {
    queueReplacement({
      ...mark,
      stroke: { ...stroke.value, color: `${color.value}${mark.stroke.color.slice(7)}` },
    })
  }
}

watch([color, fontSize, strokeWidth, blockSize, brushWidth], updateSelectedOptions)

function handleWheel(event: WheelEvent) {
  if (!displayed.value) return
  const target = event.target
  const surface = editorSurface.value
  const overImage = target instanceof Node && Boolean(surface?.contains(target))
  const overOptions =
    target instanceof Element &&
    Boolean(target.closest('.annotation-options')) &&
    toolbar.value?.contains(target)
  const overText = overImage && target instanceof HTMLTextAreaElement
  const drawing = Boolean(gesture.value)
  if (panning.value && overImage) {
    event.preventDefault()
    return
  }
  if (overImage && (event.ctrlKey || (!drawing && !overText && !event.altKey))) {
    if (!drawing && imageReady.value) viewport.zoom(event)
    else if (event.ctrlKey) event.preventDefault()
    return
  }
  const kind = sizingKind.value
  if (!kind || (!overOptions && !overImage && !drawing)) return

  const setting =
    kind === 'text'
      ? 'fontSize'
      : kind === 'mosaicBrush'
        ? 'brushWidth'
        : kind === 'mosaic'
          ? 'blockSize'
          : 'strokeWidth'
  const direction = readWheel(event, setting)
  const savingSelection = editing.value?.kind === 'replace' && !textDraft.value
  if (!direction || (!savingSelection && (busy.value || !imageReady.value))) return
  if (overImage && surface && !selected.value && !gesture.value && !textDraft.value) {
    const bounds = surface.getBoundingClientRect()
    const point = imagePoint({ x: event.clientX, y: event.clientY }, bounds)
    const index = annotationAt(point, bounds, kind)
    if (index >= 0) pickAnnotation(index)
  }
  adjustSize(setting, direction)
}

function imagePoint(client: Point, bounds: Rect) {
  return clientToImage(client, bounds, {
    width: props.image.widthPx,
    height: props.image.heightPx,
  })
}

function pointerPoint(event: PointerEvent) {
  return imagePoint(
    { x: event.clientX, y: event.clientY },
    (event.currentTarget as HTMLElement).getBoundingClientRect(),
  )
}

function annotationAt(point: Point, bounds: Rect, kind?: Annotation['kind']) {
  const tolerance =
    5 * Math.max(props.image.widthPx / bounds.width, props.image.heightPx / bounds.height)
  for (let index = annotations.value.length - 1; index >= 0; index--) {
    const mark = annotations.value[index]
    if (mark && (!kind || mark.kind === kind) && hitAnnotation(mark, point, tolerance)) return index
  }
  return -1
}

function insideImage(point: Point): Point {
  return {
    x: Math.min(point.x, props.image.widthPx - 1),
    y: Math.min(point.y, props.image.heightPx - 1),
  }
}

function appendPoint(points: Point[], next: Point) {
  const last = points.at(-1)
  if (last?.x === next.x && last.y === next.y) return points
  const kept = points.length < 2_048 ? points : points.filter((_, index) => index % 2 === 0)
  return [...kept, next]
}

function beginDrag(event: PointerEvent) {
  if (!event.isPrimary || !displayed.value || gesture.value || panning.value) return
  const primary = event.button === 0
  const tool = activeTool.value
  if (primary && event.target instanceof HTMLTextAreaElement) return
  if (event.button === 1 || (primary && (spaceHeld.value || (!tool && !textDraft.value)))) {
    if (viewport.beginPan(event, primary && !spaceHeld.value)) {
      if (primary && spaceHeld.value) usedSpaceToPan = true
      event.preventDefault()
    }
    return
  }
  if (!primary || busy.value || !imageReady.value || replacement.value) return
  const point = pointerPoint(event)
  const bounds = (event.currentTarget as HTMLElement).getBoundingClientRect()
  if (textDraft.value) {
    event.preventDefault()
    finishText()
    return
  }
  if (!tool) return
  viewport.keepPlacement()
  if (tool === 'text') {
    event.preventDefault()
    const index = annotationAt(point, bounds, 'text')
    if (index >= 0) {
      pickAnnotation(index)
      editSelectedText()
      return
    }
    selectedIndex.value = null
    startText(
      textAnnotationOrigin(
        point,
        { width: props.image.widthPx, height: props.image.heightPx },
        fontSize.value,
      ),
      null,
      '',
    )
    return
  }
  selectedIndex.value = null
  const drawingTool = tool === 'mosaic' && mosaicMode.value === 'brush' ? 'mosaicBrush' : tool
  gesture.value = {
    pointerId: event.pointerId,
    tool: drawingTool,
    start: point,
    end: point,
    points: [insideImage(point)],
  }
  const surface = event.currentTarget as HTMLElement
  surface.setPointerCapture(event.pointerId)
  event.preventDefault()
}

function moveDrag(event: PointerEvent) {
  if (viewport.movePan(event)) return
  const current = gesture.value
  if (!current || event.pointerId !== current.pointerId) return
  const end = pointerPoint(event)
  if (end.x === current.end.x && end.y === current.end.y) return
  const points =
    current.tool === 'pen' || current.tool === 'mosaicBrush'
      ? appendPoint(current.points, insideImage(end))
      : current.points
  gesture.value = { ...current, end, points }
}

function completeDrag(event: PointerEvent) {
  const browsing = viewport.completePan(event)
  if (browsing) {
    if (
      browsing === 'clicked' &&
      event.button === 0 &&
      !activeTool.value &&
      !ocrOpen.value &&
      !busy.value &&
      !replacement.value &&
      imageReady.value
    ) {
      const bounds = (event.currentTarget as HTMLElement).getBoundingClientRect()
      pickAnnotation(annotationAt(pointerPoint(event), bounds))
    }
    return
  }
  const current = gesture.value
  if (!current || event.pointerId !== current.pointerId) return
  moveDrag(event)
  const operation = gestureAnnotation(gesture.value ?? current)
  gesture.value = null
  if (operation) void apply({ kind: 'apply', operation })
}

function gestureAnnotation(current: Gesture): Annotation | null {
  const { tool, points } = current
  if (tool === 'arrow') {
    const start = insideImage(current.start)
    const end = insideImage(current.end)
    if (start.x === end.x && start.y === end.y) return null
    return { kind: 'arrow', start, end, stroke: stroke.value }
  }
  if (tool === 'pen' || tool === 'mosaicBrush') {
    if (points.length < 2) return null
    return tool === 'pen'
      ? { kind: 'pen', points, stroke: stroke.value }
      : { kind: 'mosaicBrush', points, widthPx: brushWidth.value, blockSizePx: blockSize.value }
  }
  const bounds = rectBetween(current.start, current.end)
  if (!bounds.width || !bounds.height) return null
  return tool === 'mosaic'
    ? { kind: 'mosaic', bounds, blockSizePx: blockSize.value }
    : { kind: 'rectangle', bounds, stroke: stroke.value }
}

function cancelDrag(event: PointerEvent) {
  if (viewport.cancelPan(event)) return
  if (gesture.value?.pointerId === event.pointerId) gesture.value = null
}

function startText(position: Point, index: number | null, text: string) {
  textComposing.value = false
  textValue.value = text
  textDraft.value = { position, index }
  notice.value = ''
  error.value = ''
}

function clearTextDraft() {
  textDraft.value = null
  textComposing.value = false
  textValue.value = ''
}

function finishText() {
  const draft = textDraft.value
  if (!draft || textComposing.value || busy.value || !imageReady.value) return
  if (waitingForText.value) {
    clearTextDraft()
    return
  }
  const original = draft.index === null ? undefined : annotations.value[draft.index]
  const operation: Annotation = {
    kind: 'text',
    position: draft.position,
    text: textValue.value,
    color: `${color.value}${original?.kind === 'text' ? original.color.slice(7) : 'FF'}`,
    fontSizePx: fontSize.value,
  }
  if (
    !operation.text.trim() ||
    (original?.kind === 'text' &&
      operation.text === original.text &&
      operation.color === original.color &&
      operation.fontSizePx === original.fontSizePx)
  ) {
    clearTextDraft()
    if (draft.index !== null) pickAnnotation(draft.index)
    return
  }
  if (draft.index === null) void apply({ kind: 'apply', operation })
  else void apply({ kind: 'replace', index: draft.index, operation })
}

function editSelectedText() {
  const mark = selected.value
  const index = selectedIndex.value
  if (mark?.kind !== 'text' || index === null || busy.value || replacement.value || textDraft.value)
    return
  if (backdropFailed.value) retryBackdrop()
  startText(mark.position, index, mark.text)
}

async function apply(change: EditChange) {
  if (busy.value || !imageReady.value || (replacement.value && change.kind !== 'replace')) return
  const image = props.image
  error.value = ''
  notice.value = ''
  editing.value = change
  let updatedPreview = false
  try {
    const updated = await toolboxRequest<ImageRef>('image_edit', { image, change })
    if (isCurrent(image) && editing.value === change) {
      newSelection =
        change.kind === 'apply' ? { image: updated, index: annotations.value.length } : undefined
      updatedPreview = true
      emit('edit', updated)
    }
  } catch (failure) {
    if (isCurrent(image)) error.value = toolboxError(failure, '无法应用标注，请重试。')
  } finally {
    if (mounted && editing.value === change && !updatedPreview) {
      editing.value = null
      replacement.value = null
      if (selectedIndex.value !== null && !textDraft.value) pickAnnotation(selectedIndex.value)
    }
  }
}

async function output(action: OutputAction) {
  if (busy.value || !imageReady.value || !props.pngSupported) return
  const image = props.image
  error.value = ''
  notice.value = ''
  operation.value = action
  try {
    const result = await job.run(() =>
      toolboxRequest<JobSnapshot<{ action: OutputAction; format: string }>>('image_output', {
        image,
        action,
        options: { format: 'png' },
      }),
    )
    if (!isCurrent(image) || !result) return
    if (result.state === 'failed') throw result.error
    if (result.state === 'cancelled') {
      notice.value = action === 'saveImage' ? '已取消保存，标注仍然保留。' : '已取消复制。'
      return
    }
    if (result.state === 'succeeded') {
      notice.value = action === 'copyImage' ? '已复制图片。' : '已保存 PNG。'
      if (props.anchor) emit('finish', image)
    }
  } catch (failure) {
    if (isCurrent(image)) error.value = toolboxError(failure, '无法输出图片，标注仍然保留。')
  } finally {
    if (mounted) operation.value = null
  }
}

async function createPin() {
  if (busy.value || !imageReady.value) return
  const image = props.image
  error.value = ''
  notice.value = ''
  operation.value = 'pin'
  try {
    await toolboxRequest<{ pinId: string; revision: number }>('pin_create', {
      source: { kind: 'image', image },
    })
    if (isCurrent(image)) {
      notice.value = '图片已贴到桌面。'
      if (props.anchor) emit('finish', image)
    }
  } catch (failure) {
    if (isCurrent(image)) error.value = toolboxError(failure, '无法创建桌面贴图。')
  } finally {
    if (mounted) operation.value = null
  }
}

async function addToCollage() {
  if (actionsDisabled.value || !props.allowCollage) return
  const image = props.image
  error.value = ''
  notice.value = ''
  if (props.anchor) {
    emit('collage', image)
    return
  }
  operation.value = 'collage'
  try {
    await toolboxRequest('collage_add_image', { image })
    if (isCurrent(image)) notice.value = '已加入拼图。'
  } catch (failure) {
    if (isCurrent(image)) error.value = toolboxError(failure, '无法加入拼图，请重试。')
  } finally {
    if (mounted) operation.value = null
  }
}

function openOcr() {
  if (busy.value || !imageReady.value) return
  activeTool.value = null
  selectedIndex.value = null
  clearTextDraft()
  ocrOpen.value = true
  if (!ocrResult.value && props.languages.length) {
    void scan(
      props.languages.find((value) => value === 'eng+chi_sim' || value === 'chi_sim') ??
        props.languages[0]!,
    )
  }
}

async function scan(language: string) {
  if (busy.value || !props.languages.includes(language)) return
  const image = props.image
  operation.value = 'ocr'
  ocrError.value = ''
  notice.value = ''
  try {
    const result = await job.run(() =>
      toolboxRequest<JobSnapshot<OcrResult>>('ocr_start', { image, language }),
    )
    if (!isCurrent(image) || !result) return
    if (result.state === 'failed') throw result.error
    if (result.state === 'succeeded') ocrResult.value = result.result
    if (result.state === 'cancelled') notice.value = '已取消识字。'
  } catch (failure) {
    if (isCurrent(image)) ocrError.value = toolboxError(failure, '识字未完成，请重试。')
  } finally {
    if (mounted) operation.value = null
  }
}

function closeOcr() {
  ocrOpen.value = false
  highlights.value = []
  if (operation.value === 'ocr') void job.cancel()
}

async function copyText(text: string) {
  if (busy.value || !text) return
  operation.value = 'text'
  notice.value = ''
  ocrError.value = ''
  try {
    await toolboxRequest<{ status: 'copied' }>('text_copy', { text })
    if (mounted) notice.value = '已复制文字。'
  } catch (failure) {
    if (mounted) ocrError.value = toolboxError(failure, '无法复制文字。')
  } finally {
    if (mounted) operation.value = null
  }
}

function handleKey(event: KeyboardEvent) {
  if (event.defaultPrevented || event.isComposing || textComposing.value || event.keyCode === 229)
    return
  const target = event.target
  if (event.key === 'Escape') {
    if (toolbarDrag.cancel() || viewport.cancelPan()) {
      event.preventDefault()
      return
    }
    if (
      textDraft.value &&
      target instanceof HTMLElement &&
      target.matches('.annotation-options :is(input, select)')
    )
      return
    if (textDraft.value) finishText()
    else if (gesture.value) gesture.value = null
    else if (replacement.value) return
    else if (selectedIndex.value !== null) selectedIndex.value = null
    else if (ocrOpen.value) closeOcr()
    else if (jobPending.value) void job.cancel()
    else if (!busy.value) emit('close')
    event.preventDefault()
    return
  }
  if (target instanceof Element && target.closest('input, textarea, select, [contenteditable]'))
    return
  if (
    event.key === ' ' &&
    !event.ctrlKey &&
    !event.altKey &&
    !event.metaKey &&
    displayed.value &&
    !gesture.value &&
    (spaceHeld.value || editorSurface.value?.matches(':hover'))
  ) {
    if (!(target instanceof HTMLButtonElement) || usedSpaceToPan) event.preventDefault()
    spaceHeld.value = true
    return
  }
  if (textPending.value) return
  const key = event.key.toLowerCase()
  if (props.allowCollage && event.altKey && !event.ctrlKey && !event.metaKey && key === 'd') {
    event.preventDefault()
    if (!event.repeat) void addToCollage()
    return
  }
  if (
    event.ctrlKey &&
    key === 'c' &&
    !event.shiftKey &&
    !event.altKey &&
    !event.metaKey &&
    !props.collageCapture &&
    !actionsDisabled.value &&
    props.pngSupported &&
    window.getSelection()?.isCollapsed !== false
  ) {
    event.preventDefault()
    if (!event.repeat) void output('copyImage')
  } else if (event.ctrlKey && key === 'z') {
    event.preventDefault()
    void apply({ kind: event.shiftKey ? 'redo' : 'undo' })
  }
}

function handleKeyUp(event: KeyboardEvent) {
  if (event.key !== ' ' || !spaceHeld.value) return
  if (usedSpaceToPan) event.preventDefault()
  clearSpace()
}

function clearSpace() {
  spaceHeld.value = false
  usedSpaceToPan = false
}

onMounted(() => {
  mounted = true
  window.addEventListener('keydown', handleKey)
  window.addEventListener('keyup', handleKeyUp)
  window.addEventListener('blur', clearSpace)
  window.addEventListener('wheel', handleWheel, { capture: true, passive: false })
})

onUnmounted(() => {
  mounted = false
  window.clearTimeout(replacementTimer)
  window.removeEventListener('keydown', handleKey)
  window.removeEventListener('keyup', handleKeyUp)
  window.removeEventListener('blur', clearSpace)
  window.removeEventListener('wheel', handleWheel, true)
})
</script>

<template>
  <section class="toolbox-editor" :class="{ 'is-overlay-editor': anchor }" aria-label="截图标注">
    <div
      ref="editor-stage"
      class="editor-stage"
      :aria-busy="loading || editing !== null || waitingForText"
    >
      <div class="editor-aperture" :style="apertureStyle">
        <div
          ref="editor-surface"
          class="editor-surface"
          :class="{
            'is-panning': panning,
            'is-movable': !activeTool || spaceHeld,
            'is-text-tool': activeTool === 'text',
          }"
          :style="surfaceStyle"
          @pointerdown="beginDrag"
          @pointermove="moveDrag"
          @pointerup="completeDrag"
          @pointercancel="cancelDrag"
          @lostpointercapture="cancelDrag"
          @auxclick.middle.prevent
          @dblclick="!spaceHeld && editSelectedText()"
        >
          <div ref="image-layer" class="editor-image-layer" role="img" aria-label="当前成图" />
          <AnnotationPreview v-if="vectorDraft" :mark="vectorDraft" :view-box="viewBox" />
          <MosaicPreview
            v-if="previewSource && mosaicDraft"
            :source="previewSource"
            :image-width="image.widthPx"
            :image-height="image.heightPx"
            :draft="mosaicDraft"
            :block-size-px="mosaicDraft.blockSizePx"
          />
          <svg
            v-if="displayed"
            class="editor-markup"
            :viewBox="viewBox"
            preserveAspectRatio="none"
            aria-hidden="true"
          >
            <rect
              v-for="word in highlights"
              :key="word.id"
              :x="word.rect.x"
              :y="word.rect.y"
              :width="word.rect.width"
              :height="word.rect.height"
              class="ocr-word"
            />
            <rect
              v-if="draftRect"
              :x="draftRect.x"
              :y="draftRect.y"
              :width="draftRect.width"
              :height="draftRect.height"
              fill="none"
              class="selected-annotation"
              vector-effect="non-scaling-stroke"
            />
            <rect
              v-if="selectedBounds && !textDraft"
              :x="selectedBounds.x"
              :y="selectedBounds.y"
              :width="selectedBounds.width"
              :height="selectedBounds.height"
              class="selected-annotation"
              vector-effect="non-scaling-stroke"
            />
          </svg>
          <AnnotationTextInput
            v-if="textDraft && !waitingForText"
            v-model="textValue"
            v-model:composing="textComposing"
            :position="textDraft.position"
            :image-width="image.widthPx"
            :image-height="image.heightPx"
            :surface-width="imageRect.width"
            :font-size="fontSize"
            :color="color"
            :readonly="busy"
          />
        </div>
      </div>
    </div>

    <div
      ref="toolbar"
      class="editor-toolbar"
      :class="{ 'is-dragging': toolbarDragging }"
      :style="toolbarPosition"
      aria-label="截图工具条"
      @pointerdown="beginToolbarDrag"
      @pointermove="toolbarDrag.move"
      @pointerup="toolbarDrag.complete"
      @pointercancel="toolbarDrag.cancel"
      @lostpointercapture="toolbarDrag.cancel"
    >
      <div class="editor-tools" aria-label="标注工具">
        <button
          v-if="anchor && workArea"
          type="button"
          class="toolbox-button is-icon editor-toolbar-grip"
          aria-label="移动截图工具条"
          title="拖动工具条 · 方向键微调 · 双击复位"
          @pointerdown="toolbarDrag.begin"
          @keydown="toolbarDrag.nudge"
          @dblclick="toolbarDrag.reset"
        >
          <ToolboxIcon name="grip" />
        </button>
        <button
          type="button"
          class="toolbox-button editor-move"
          title="拖动移动图片 · 滚轮缩放 · 单击选择标注"
          :aria-pressed="!activeTool && !ocrOpen"
          :disabled="!displayed || Boolean(gesture) || textPending"
          @click="chooseSelection"
        >
          <ToolboxIcon name="move" />移动图片
        </button>
        <button
          v-for="tool in tools"
          :key="tool.id"
          type="button"
          class="toolbox-button is-icon"
          :aria-label="tool.label"
          :title="`${tool.label} · 空格＋左键或中键拖动图片 · 滚轮缩放`"
          :aria-pressed="activeTool === tool.id"
          :disabled="actionsDisabled"
          @click="chooseTool(tool.id)"
        >
          <ToolboxIcon :name="tool.id" />
        </button>
        <button
          type="button"
          class="toolbox-button is-icon"
          aria-label="撤销"
          title="撤销"
          :disabled="actionsDisabled"
          @click="apply({ kind: 'undo' })"
        >
          <ToolboxIcon name="undo" />
        </button>
        <button
          type="button"
          class="toolbox-button is-icon"
          aria-label="重做"
          title="重做"
          :disabled="actionsDisabled"
          @click="apply({ kind: 'redo' })"
        >
          <ToolboxIcon name="redo" />
        </button>
        <button
          type="button"
          class="toolbox-button editor-zoom"
          aria-label="还原图片视图"
          :title="`${image.widthPx} × ${image.heightPx} px · 点击还原视图`"
          :disabled="!displayed || Boolean(gesture || textDraft)"
          @click="viewport.reset"
        >
          {{ zoomLabel }}
        </button>
      </div>
      <CaptureSelectionActions
        v-if="anchor && !collageCapture"
        :disabled="actionsDisabled"
        :recording-disabled="recordingDisabled"
        :longshot-unavailable="longshotUnavailable"
        @longshot="emit('longshot', $event)"
        @record="emit('record')"
      />
      <div class="editor-actions" aria-label="成图操作">
        <button
          v-if="!collageCapture"
          type="button"
          class="toolbox-button"
          :disabled="actionsDisabled"
          @click="openOcr"
        >
          识字
        </button>
        <button
          v-if="!collageCapture"
          type="button"
          class="toolbox-button is-icon"
          title="贴到桌面"
          aria-label="贴到桌面"
          :disabled="actionsDisabled"
          @click="createPin"
        >
          <ToolboxIcon name="pushpin" />
        </button>
        <button
          v-if="allowCollage"
          type="button"
          class="toolbox-button"
          :class="{ 'is-primary': collageCapture, 'is-icon': !collageCapture }"
          title="加入拼图（Alt+D）"
          aria-label="加入拼图"
          aria-keyshortcuts="Alt+D"
          :disabled="actionsDisabled"
          @click="addToCollage"
        >
          <ToolboxIcon name="collage" />
          <template v-if="collageCapture">加入拼图</template>
        </button>
        <button
          v-if="!collageCapture"
          type="button"
          class="toolbox-button"
          :disabled="actionsDisabled || !pngSupported"
          @click="output('saveImage')"
        >
          保存
        </button>
        <button
          v-if="!collageCapture"
          type="button"
          class="toolbox-button is-primary"
          title="复制图片（Ctrl+C）"
          aria-keyshortcuts="Control+C"
          :disabled="actionsDisabled || !pngSupported"
          @click="output('copyImage')"
        >
          复制图片
        </button>
        <button
          type="button"
          class="toolbox-button is-icon"
          title="取消截图"
          aria-label="取消截图"
          :disabled="
            editing !== null ||
            operation !== null ||
            finishing ||
            textPending ||
            Boolean(replacement)
          "
          @click="emit('close')"
        >
          <ToolboxIcon name="close" />
        </button>
      </div>
      <AnnotationOptions
        v-if="optionsTool"
        v-model:color="color"
        v-model:stroke-width="strokeWidth"
        v-model:font-size="fontSize"
        :mosaic-mode="mosaicMode"
        v-model:brush-width="brushWidth"
        v-model:block-size="blockSize"
        :tool="optionsTool"
        :selected="Boolean(selected)"
        :drawing-tool="Boolean(activeTool)"
        :text-editing="Boolean(textDraft) && !waitingForText"
        :disabled="busy || !imageReady || waitingForText || Boolean(gesture || replacement)"
        @update:mosaic-mode="changeMosaicMode"
      />
      <div v-if="activity || notice || error || cancelError" class="editor-status">
        <p v-if="error || cancelError" class="toolbox-warning" role="alert">
          {{ error || cancelError }}
        </p>
        <button
          v-if="previewFailed"
          type="button"
          class="toolbox-button"
          @click="previewAttempt += 1"
        >
          重试读取成图
        </button>
        <p v-else class="toolbox-muted" role="status">{{ activity || notice }}</p>
        <button
          v-if="jobPending"
          type="button"
          class="toolbox-button"
          :disabled="cancelling"
          @click="job.cancel"
        >
          {{ cancelling ? '取消中…' : '取消处理' }}
        </button>
      </div>
    </div>

    <OcrPanel
      v-if="ocrOpen"
      class="editor-ocr"
      :style="ocrPosition"
      :result="ocrResult"
      :languages="languages"
      :busy="busy"
      :allow-translation="allowTranslation"
      :error="
        ocrError || (!languages.length ? ocrUnavailable || '本机没有可用的离线识字语言资源。' : '')
      "
      @scan="scan"
      @highlight="highlights = $event"
      @copy="copyText"
      @translate="emit('translate', $event)"
      @close="closeOcr"
    />
  </section>
</template>

<style scoped>
.toolbox-editor {
  display: grid;
  min-width: 0;
  gap: 9px;
}

.editor-stage {
  position: relative;
  height: clamp(156px, calc(38vh + 24px), 494px);
  min-width: 0;
  overflow: hidden;
  border-radius: 9px;
  background: radial-gradient(ellipse at 48% 25%, var(--hover-surface), var(--paper-recessed));
}

.editor-aperture {
  position: absolute;
  overflow: clip;
  box-shadow:
    0 0 0 1px var(--selection),
    0 4px 16px var(--shadow);
}

.editor-surface {
  position: absolute;
  cursor: crosshair;
  touch-action: none;
}

.editor-image-layer,
.editor-image-layer :deep(img),
.editor-image-layer :deep(canvas),
.editor-markup {
  position: absolute;
  inset: 0;
  display: block;
  width: 100%;
  height: 100%;
}

.editor-image-layer {
  pointer-events: none;
  user-select: none;
}

.editor-image-layer :deep(img),
.editor-image-layer :deep(canvas) {
  object-fit: fill;
}

.editor-markup {
  stroke: none;
  pointer-events: none;
}

.editor-surface.is-text-tool {
  cursor: text;
}

.editor-surface.is-movable {
  cursor: grab;
}

.editor-surface.is-panning,
.editor-surface.is-panning :deep(.annotation-text-input) {
  cursor: grabbing;
}

.ocr-word {
  fill: #fadf5070;
  stroke: #f1bd36;
  stroke-width: 2;
}

.selected-annotation {
  fill: none;
  stroke: var(--selection);
  stroke-width: 1.5;
  stroke-dasharray: 4 3;
  pointer-events: none;
}

.editor-toolbar {
  display: flex;
  width: max-content;
  max-width: 100%;
  flex-wrap: wrap;
  gap: 4px 8px;
  align-items: center;
  justify-content: center;
  justify-self: center;
  padding: 5px;
  border: 1px solid var(--paper-edge);
  border-radius: 11px;
  background: var(--paper-bright);
  box-shadow: 0 3px 12px var(--shadow);
}

.editor-tools,
.editor-actions,
.editor-status {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  align-items: center;
  justify-content: center;
}

.editor-toolbar .toolbox-button {
  min-height: 31px;
  padding-inline: 7px;
  font-size: 12px;
}

.editor-toolbar .is-icon {
  min-width: 31px;
  padding-inline: 4px;
}

.editor-toolbar .editor-toolbar-grip {
  min-width: 34px;
  color: var(--muted-ink);
  cursor: grab;
  touch-action: none;
}

.editor-toolbar.is-dragging .editor-toolbar-grip {
  cursor: grabbing;
}

.editor-toolbar .editor-move {
  white-space: nowrap;
}

.editor-toolbar .editor-zoom {
  min-width: 48px;
  font-family: var(--numbers);
  font-variant-numeric: tabular-nums;
}

.editor-status {
  width: 100%;
}

.is-overlay-editor {
  position: fixed;
  z-index: 2;
  inset: 0;
  pointer-events: none;
}

.is-overlay-editor .editor-stage {
  height: 100%;
  border-radius: 0;
  background: transparent;
}

.is-overlay-editor .editor-aperture {
  box-shadow: 0 0 0 200vmax #19142d8a;
  pointer-events: auto;
}

.is-overlay-editor .editor-aperture::after {
  position: absolute;
  inset: 0;
  box-shadow: inset 0 0 0 var(--selection-stroke-width, 2px) var(--selection);
  pointer-events: none;
  content: '';
}

.is-overlay-editor .editor-toolbar {
  position: absolute;
  z-index: 3;
  overflow: auto;
  cursor: grab;
  pointer-events: auto;
}

.is-overlay-editor .editor-toolbar.is-dragging {
  cursor: grabbing;
}

.is-overlay-editor .editor-toolbar :deep(.annotation-options) {
  cursor: default;
}

.is-overlay-editor .editor-ocr {
  position: absolute;
  z-index: 4;
  top: 12px;
  right: 12px;
  width: min(360px, calc(100% - 24px));
  max-height: calc(100% - 24px);
  overflow: auto;
  pointer-events: auto;
}
</style>
