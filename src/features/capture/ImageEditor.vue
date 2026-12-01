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
import { readImageUrl, sameImage, toolboxError, toolboxRequest } from '../toolbox/toolboxApi'
import ToolboxIcon from '../toolbox/ToolboxIcon.vue'
import {
  annotationBounds,
  hitAnnotation,
  resizeAnnotationBounds,
  resizeAnnotationPath,
  resizeArrowEnd,
  wheelSizedLength,
} from './annotationGeometry'
import AnnotationOptions from './AnnotationOptions.vue'
import AnnotationPreview from './AnnotationPreview.vue'
import { clamp, clientToImage, positionToolbar, rectBetween } from './geometry'
import MosaicPreview from './MosaicPreview.vue'
import OcrPanel from './OcrPanel.vue'
import { useAnnotationBackdrop } from './useAnnotationBackdrop'
import { useAnnotationSizing } from './useAnnotationSizing'
import { useImageJob } from './useImageJob'
import { usePngPreview } from './usePngPreview'

type Tool = Exclude<Annotation['kind'], 'mosaicBrush'>
type OutputAction = 'copyImage' | 'saveImage'

interface Gesture {
  pointerId: number
  tool: Exclude<Annotation['kind'], 'text'>
  start: Point
  end: Point
  points: Point[]
  sizeOffset: Point
  lengthOffset?: number
  pathScale?: number
}

interface SelectedAnnotation {
  index: number
  operation: Annotation
}

const props = withDefaults(
  defineProps<{
    image: ImageRef
    anchor?: Rect
    workArea?: Rect
    languages?: string[]
    ocrUnavailable?: string
    pngSupported?: boolean
    finishing?: boolean
  }>(),
  { languages: () => [], pngSupported: true },
)

const emit = defineEmits<{
  edit: [image: ImageRef]
  finish: [image: ImageRef]
  close: []
}>()

const tools = [
  { id: 'rectangle', label: '矩形' },
  { id: 'arrow', label: '箭头' },
  { id: 'pen', label: '画笔' },
  { id: 'text', label: '文字' },
  { id: 'mosaic', label: '马赛克' },
] as const

const activeTool = ref<Tool | null>(null)
const color = ref('#7746c6')
const mosaicMode = ref<'brush' | 'rectangle'>('brush')
const { strokeWidth, fontSize, brushWidth, blockSize, resizeWithWheel, readWheel } =
  useAnnotationSizing()
const { url: imageUrl, replace: replaceImageUrl } = usePngPreview()
const imageElement = useTemplateRef<HTMLImageElement>('image')
const editorSurface = useTemplateRef<HTMLElement>('editor-surface')
const surfaceWidth = ref(0)
const loading = ref(false)
const editing = ref(false)
const operation = ref<'ocr' | 'copyImage' | 'saveImage' | 'pin' | 'text' | null>(null)
const error = ref('')
const notice = ref('')
const gesture = shallowRef<Gesture | null>(null)
const annotations = shallowRef<Annotation[]>([])
const selectedIndex = ref<number | null>(null)
const cleanImage = useAnnotationBackdrop(() => props.image, selectedIndex)
const replacement = shallowRef<SelectedAnnotation | null>(null)
const selected = computed(() =>
  selectedIndex.value === null
    ? undefined
    : (replacement.value?.operation ?? annotations.value[selectedIndex.value]),
)
const selectedBounds = computed(() => selected.value && annotationBounds(selected.value))
const showCleanImage = computed(() =>
  Boolean(
    cleanImage.value && (replacement.value || (selected.value?.kind === 'text' && textPoint.value)),
  ),
)
const optionsTool = computed(() => {
  const tool = selected.value?.kind ?? activeTool.value
  return tool === 'mosaicBrush' ? 'mosaic' : tool
})
const textPoint = shallowRef<Point | null>(null)
const textValue = ref('')
const textInput = useTemplateRef<HTMLTextAreaElement>('text-input')
const toolbar = useTemplateRef<HTMLElement>('toolbar')
const toolbarSize = ref({ width: 0, height: 0 })
const ocrOpen = ref(false)
const ocrResult = shallowRef<OcrResult | null>(null)
const ocrError = ref('')
const highlights = shallowRef<OcrWord[]>([])
const job = useImageJob()
const jobPending = job.pending
const cancelling = job.cancelling
const cancelError = job.cancelError
const busy = computed(
  () => loading.value || editing.value || operation.value !== null || Boolean(props.finishing),
)
const stroke = computed(() => ({ color: `${color.value}FF`, widthPx: strokeWidth.value }))
const textPending = computed(() => Boolean(textPoint.value && textValue.value.trim()))
const actionsDisabled = computed(
  () =>
    busy.value ||
    !imageUrl.value ||
    Boolean(gesture.value || replacement.value) ||
    textPending.value,
)
const textDraftStyle = computed(() => {
  const point = textPoint.value
  if (!point) return undefined
  const { widthPx, heightPx } = props.image
  const rgb = Number.parseInt(color.value.slice(1), 16)
  const lightness = (rgb >> 16) * 0.299 + ((rgb >> 8) & 255) * 0.587 + (rgb & 255) * 0.114
  return {
    '--draft-x': `${(point.x / widthPx) * 100}%`,
    '--draft-y': `${(point.y / heightPx) * 100}%`,
    fontSize: `${Math.max(1, (fontSize.value * surfaceWidth.value) / widthPx)}px`,
    backgroundColor: lightness > 145 ? '#372842ed' : '#fffdfbed',
    color: color.value,
  }
})
const viewBox = computed(() => `0 0 ${props.image.widthPx} ${props.image.heightPx}`)
const imageSize = computed(() => ({ width: props.image.widthPx, height: props.image.heightPx }))
function gestureBounds(current: Gesture, limit: { width: number; height: number }) {
  const { start, end, sizeOffset } = current
  const adjusted = (delta: number, offset: number) =>
    Math.sign(delta) * Math.max(1, Math.abs(delta) + offset)
  return rectBetween(start, {
    x: clamp(start.x + adjusted(end.x - start.x, sizeOffset.x), 0, limit.width),
    y: clamp(start.y + adjusted(end.y - start.y, sizeOffset.y), 0, limit.height),
  })
}
const draftRect = computed(() =>
  gesture.value ? gestureBounds(gesture.value, imageSize.value) : null,
)
const dimensions = computed(() => {
  const shape = selected.value
  const drawing = gesture.value
  const bounds =
    shape?.kind === 'rectangle' || shape?.kind === 'mosaic'
      ? shape.bounds
      : drawing?.tool === 'rectangle' || drawing?.tool === 'mosaic'
        ? draftRect.value
        : null
  if (bounds?.width && bounds.height) return `框 ${bounds.width} × ${bounds.height}`
  const tool = optionsTool.value
  if (tool === 'text') return `字号 ${fontSize.value} px`
  const arrow =
    shape?.kind === 'arrow'
      ? shape
      : drawing?.tool === 'arrow'
        ? { start: insideImage(drawing.start), end: arrowEnd(drawing) }
        : null
  if (arrow)
    return `箭头 ${Math.round(Math.hypot(arrow.end.x - arrow.start.x, arrow.end.y - arrow.start.y))} px`
  if (tool === 'pen' || tool === 'arrow') return `线宽 ${strokeWidth.value} px`
  if (tool === 'mosaic')
    return mosaicMode.value === 'brush'
      ? `笔刷 ${brushWidth.value} px`
      : `像素块 ${blockSize.value} px`
  return `${props.image.widthPx} × ${props.image.heightPx}`
})
const previewMark = computed<Annotation | null>(() => {
  if (showCleanImage.value && replacement.value && !textPoint.value)
    return replacement.value.operation
  const current = gesture.value
  if (!current) return null
  if (current.tool === 'arrow')
    return {
      kind: 'arrow',
      start: insideImage(current.start),
      end: arrowEnd(current),
      stroke: stroke.value,
    }
  if (current.tool === 'pen')
    return { kind: 'pen', points: gesturePath(current), stroke: stroke.value }
  if (current.tool === 'mosaicBrush')
    return {
      kind: 'mosaicBrush',
      points: gesturePath(current),
      widthPx: brushWidth.value,
      blockSizePx: blockSize.value,
    }
  const bounds = draftRect.value
  if (!bounds?.width || !bounds.height) return null
  return current.tool === 'mosaic'
    ? { kind: 'mosaic', bounds, blockSizePx: blockSize.value }
    : { kind: 'rectangle', bounds, stroke: stroke.value }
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
const mosaicSource = computed(() => (showCleanImage.value ? cleanImage.value : imageElement.value))
const surfaceStyle = computed(() => {
  const anchor = props.anchor
  if (anchor)
    return {
      left: `${anchor.x}px`,
      top: `${anchor.y}px`,
      width: `${anchor.width}px`,
      height: `${anchor.height}px`,
    }
  const { widthPx, heightPx } = props.image
  return {
    aspectRatio: `${widthPx} / ${heightPx}`,
    width: `min(100%, ${Math.max(widthPx, 200)}px, ${(38 * widthPx) / heightPx}vh)`,
  }
})

const toolbarStyle = computed(() => {
  if (!props.anchor || !props.workArea) return undefined
  const { x, y } = positionToolbar(props.anchor, props.workArea, toolbarSize.value)
  return { left: `${x}px`, top: `${y}px`, maxWidth: `${Math.max(1, props.workArea.width - 16)}px` }
})

const activity = computed(() => {
  if (props.finishing) return '正在结束截图…'
  if (loading.value) return '正在加载成图…'
  if (editing.value) return '正在更新标注…'
  if (operation.value === 'ocr') return '正在本地识字…'
  if (operation.value === 'copyImage') return '正在复制图片…'
  if (operation.value === 'saveImage') return '正在保存图片…'
  if (operation.value === 'pin') return '正在贴到桌面…'
  if (operation.value === 'text') return '正在复制文字…'
  return ''
})

let mounted = false
let replacementTimer: number | undefined
let newSelection: { image: ImageRef; index: number } | undefined

function isCurrent(image: ImageRef) {
  return mounted && sameImage(image, props.image)
}

watch(
  [() => props.image.assetId, () => props.image.revision],
  async (identity, previous, cleanup) => {
    const image = props.image
    let outdated = false
    cleanup(() => {
      outdated = true
    })
    loading.value = true
    if (identity[0] !== previous[0]) {
      if (newSelection && !sameImage(newSelection.image, image)) newSelection = undefined
      replaceImageUrl()
      annotations.value = []
      selectedIndex.value = null
    }
    gesture.value = null
    textPoint.value = null
    ocrResult.value = null
    ocrError.value = ''
    error.value = ''
    notice.value = ''
    highlights.value = []
    try {
      const url = await readImageUrl(image, 'preview', 1920)
      replaceImageUrl(url, !outdated)
      if (outdated) return
      const marks = await toolboxRequest<Annotation[]>('image_annotations', { image })
      if (!outdated) {
        annotations.value = marks
        if (newSelection && sameImage(newSelection.image, image)) {
          if (marks[newSelection.index]) selectedIndex.value = newSelection.index
          newSelection = undefined
        }
        if (selectedIndex.value !== null && !marks[selectedIndex.value]) selectedIndex.value = null
      }
    } catch (failure) {
      if (!outdated) {
        newSelection = undefined
        replaceImageUrl()
        error.value = toolboxError(failure, '无法打开这一版成图。请重新截图。')
      }
    } finally {
      if (!outdated) {
        replacement.value = null
        loading.value = false
      }
    }
  },
  { immediate: true },
)

watch(
  editorSurface,
  (element, _old, cleanup) => {
    if (!element) return
    const measure = () => {
      surfaceWidth.value = element.getBoundingClientRect().width
    }
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(element)
    cleanup(() => observer.disconnect())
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
  textPoint.value = null
  notice.value = activeTool.value === 'text' ? '在图上点一下，原位输入文字。' : ''
  error.value = ''
  if (activeTool.value) ocrOpen.value = false
}

function chooseSelection() {
  activeTool.value = null
  selectedIndex.value = null
  textPoint.value = null
  ocrOpen.value = false
  notice.value = '点击已有标注即可修改。'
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
  notice.value = mark.kind === 'text' ? '双击文字改内容 · 滚轮调字号' : ''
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

watch([color, fontSize, strokeWidth, blockSize, brushWidth], () => {
  const mark = selected.value
  if (!mark || textPoint.value || busy.value) return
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
})

function handleSizeWheel(event: WheelEvent) {
  const tool = optionsTool.value
  if (!tool || busy.value || !imageUrl.value) return
  const target = event.target
  const drawing = gesture.value
  const surface = editorSurface.value?.getBoundingClientRect()
  const overImage =
    surface &&
    event.clientX >= surface.left &&
    event.clientX < surface.right &&
    event.clientY >= surface.top &&
    event.clientY < surface.bottom
  const overOptions =
    target instanceof Element &&
    Boolean(target.closest('.annotation-options')) &&
    toolbar.value?.contains(target)
  if (
    !overImage &&
    !drawing &&
    !textPoint.value &&
    target instanceof Element &&
    target.closest('input')
  )
    return
  if (!overImage && !overOptions && !drawing && !textPoint.value) return
  if (event.ctrlKey || (!event.deltaY && !event.shiftKey)) return
  if (
    !selected.value &&
    !drawing &&
    !textPoint.value &&
    surface &&
    overImage &&
    !event.shiftKey &&
    Math.abs(event.deltaY) > Math.abs(event.deltaX)
  ) {
    const point = imagePoint({ x: event.clientX, y: event.clientY }, surface)
    const kind = tool === 'mosaic' && mosaicMode.value === 'brush' ? 'mosaicBrush' : tool
    const index = annotationAt(point, surface, kind)
    if (index >= 0) pickAnnotation(index)
  }
  const mark = selected.value
  const kind = drawing?.tool ?? mark?.kind
  if (event.shiftKey) {
    if (kind === 'rectangle' || kind === 'arrow' || kind === 'pen')
      resizeWithWheel(event, 'strokeWidth', true)
    else if (kind === 'mosaic') resizeWithWheel(event, 'blockSize', true)
    else if (kind === 'mosaicBrush') resizeWithWheel(event, 'brushWidth', true)
    return
  }
  if (kind === 'arrow') {
    resizeArrowWithWheel(event)
    return
  }
  if (kind === 'pen' || kind === 'mosaicBrush') {
    resizePathWithWheel(event)
    return
  }
  if (drawing?.tool === 'rectangle' || drawing?.tool === 'mosaic') {
    const direction = readWheel(event, 'drawingBounds')
    const bounds = draftRect.value
    if (direction && bounds?.width && bounds.height) {
      const raw = rectBetween(drawing.start, drawing.end)
      const next = {
        ...drawing,
        sizeOffset: {
          x: wheelSizedLength(bounds.width, direction) - raw.width,
          y: wheelSizedLength(bounds.height, direction) - raw.height,
        },
      }
      const resized = gestureBounds(next, imageSize.value)
      gesture.value = {
        ...next,
        sizeOffset: { x: resized.width - raw.width, y: resized.height - raw.height },
      }
    }
    return
  }
  if (mark?.kind === 'rectangle' || mark?.kind === 'mosaic') {
    const direction = readWheel(event, 'selectedBounds')
    if (direction) {
      const bounds = resizeAnnotationBounds(mark.bounds, direction, imageSize.value)
      if (bounds.width !== mark.bounds.width || bounds.height !== mark.bounds.height)
        queueReplacement({ ...mark, bounds })
    }
    return
  }

  if (textPoint.value || mark?.kind === 'text') resizeWithWheel(event, 'fontSize')
}

function gesturePath(drawing: Gesture, points = drawing.points) {
  return resizeAnnotationPath(points, drawing.pathScale ?? 1, imageSize.value, points[0]).points
}

function resizePathWithWheel(event: WheelEvent) {
  const drawing = gesture.value
  const mark = selected.value
  const direction = readWheel(event, drawing ? 'drawingPath' : 'selectedPath')
  if (!direction) return
  const step = 1.125 ** direction
  if (drawing) {
    const { factor } = resizeAnnotationPath(
      drawing.points,
      (drawing.pathScale ?? 1) * step,
      imageSize.value,
      drawing.points[0],
    )
    gesture.value = { ...drawing, pathScale: factor }
  } else if (mark?.kind === 'pen' || mark?.kind === 'mosaicBrush') {
    const { points } = resizeAnnotationPath(mark.points, step, imageSize.value)
    if (
      points.some(
        (point, index) => point.x !== mark.points[index]?.x || point.y !== mark.points[index]?.y,
      )
    )
      queueReplacement({ ...mark, points })
  }
}

function arrowEnd(arrow: Gesture, end = arrow.end) {
  return resizeArrowEnd(
    insideImage(arrow.start),
    insideImage(end),
    arrow.lengthOffset ?? 0,
    imageSize.value,
  )
}

function resizeArrowWithWheel(event: WheelEvent) {
  const direction = readWheel(event, 'arrowLength')
  if (!direction) return
  const drawing = gesture.value
  const mark = selected.value
  if (drawing?.tool === 'arrow') {
    const start = insideImage(drawing.start)
    const pointer = insideImage(drawing.end)
    const end = arrowEnd(drawing)
    const raw = Math.hypot(pointer.x - start.x, pointer.y - start.y)
    const length = Math.hypot(end.x - start.x, end.y - start.y)
    if (!raw || !length) return
    const next = { ...drawing, lengthOffset: wheelSizedLength(length, direction) - raw }
    const resized = arrowEnd(next)
    gesture.value = {
      ...next,
      lengthOffset: Math.hypot(resized.x - start.x, resized.y - start.y) - raw,
    }
  } else if (mark?.kind === 'arrow') {
    const length = Math.hypot(mark.end.x - mark.start.x, mark.end.y - mark.start.y)
    const end = resizeArrowEnd(
      mark.start,
      mark.end,
      wheelSizedLength(length, direction) - length,
      imageSize.value,
    )
    if (end.x !== mark.end.x || end.y !== mark.end.y) queueReplacement({ ...mark, end })
  }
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
    (event.currentTarget as SVGElement).getBoundingClientRect(),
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
  const tool = activeTool.value
  if (busy.value || !imageUrl.value || event.button !== 0 || gesture.value || replacement.value)
    return
  const point = pointerPoint(event)
  if (!tool) {
    if (ocrOpen.value) return
    if (textPoint.value) {
      placeText()
      return
    }
    pickAnnotation(annotationAt(point, (event.currentTarget as SVGElement).getBoundingClientRect()))
    event.preventDefault()
    return
  }
  if (tool === 'text') {
    event.preventDefault()
    if (textPending.value) {
      placeText()
      return
    }
    const mark = selected.value
    if (mark?.kind === 'text' && hitAnnotation(mark, point, 0)) {
      editSelectedText()
      return
    }
    selectedIndex.value = null
    textValue.value = ''
    textPoint.value = insideImage(point)
    notice.value = ''
    error.value = ''
    void nextTick(() => textInput.value?.focus({ preventScroll: true }))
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
    sizeOffset: { x: 0, y: 0 },
  }
  const surface = event.currentTarget as SVGElement
  surface.setPointerCapture(event.pointerId)
  event.preventDefault()
}

function moveDrag(event: PointerEvent) {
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
  const current = gesture.value
  if (!current || event.pointerId !== current.pointerId) return
  gesture.value = null
  const end = pointerPoint(event)
  const bounds = gestureBounds({ ...current, end }, imageSize.value)
  if (current.tool === 'arrow' && (bounds.width || bounds.height)) {
    void apply({
      kind: 'apply',
      operation: {
        kind: 'arrow',
        start: insideImage(current.start),
        end: arrowEnd(current, end),
        stroke: stroke.value,
      },
    })
  } else if (current.tool === 'pen' || current.tool === 'mosaicBrush') {
    const rawPoints = appendPoint(current.points, insideImage(end))
    if (rawPoints.length < 2) return
    const points = gesturePath(current, rawPoints)
    const annotation: Annotation =
      current.tool === 'pen'
        ? { kind: 'pen', points, stroke: stroke.value }
        : { kind: 'mosaicBrush', points, widthPx: brushWidth.value, blockSizePx: blockSize.value }
    void apply({ kind: 'apply', operation: annotation })
  } else if (current.tool === 'rectangle' && bounds.width && bounds.height) {
    void apply({ kind: 'apply', operation: { kind: 'rectangle', bounds, stroke: stroke.value } })
  } else if (current.tool === 'mosaic' && bounds.width && bounds.height) {
    void apply({
      kind: 'apply',
      operation: { kind: 'mosaic', bounds, blockSizePx: blockSize.value },
    })
  }
}

function cancelDrag(event: PointerEvent) {
  if (gesture.value?.pointerId === event.pointerId) gesture.value = null
}

function placeText() {
  const field = textInput.value
  const surface = field?.parentElement
  if (!textPending.value || !field || !surface || busy.value) return
  const mark = selected.value
  if (mark?.kind === 'text' && selectedIndex.value !== null) {
    const change: SelectedAnnotation = {
      index: selectedIndex.value,
      operation: {
        ...mark,
        text: textValue.value,
        color: `${color.value}${mark.color.slice(7)}`,
        fontSizePx: fontSize.value,
      },
    }
    replacement.value = change
    void apply({ kind: 'replace', ...change })
    return
  }
  const { left, top } = field.getBoundingClientRect()
  const position = insideImage(imagePoint({ x: left, y: top }, surface.getBoundingClientRect()))
  void apply({
    kind: 'apply',
    operation: {
      kind: 'text',
      position,
      text: textValue.value,
      color: stroke.value.color,
      fontSizePx: fontSize.value,
    },
  })
}

function editSelectedText() {
  const mark = selected.value
  if (mark?.kind !== 'text' || busy.value || replacement.value) return
  textPoint.value = mark.position
  textValue.value = mark.text
  void nextTick(() => {
    textInput.value?.focus({ preventScroll: true })
    textInput.value?.select()
  })
}

function handleTextKey(event: KeyboardEvent) {
  if (event.key !== 'Enter' || event.shiftKey || event.isComposing) return
  event.preventDefault()
  placeText()
}

async function apply(change: EditChange) {
  if (busy.value || !imageUrl.value || (replacement.value && change.kind !== 'replace')) return
  const image = props.image
  error.value = ''
  notice.value = ''
  editing.value = true
  let updatedPreview = false
  try {
    const updated = await toolboxRequest<ImageRef>('image_edit', { image, change })
    if (isCurrent(image)) {
      textPoint.value = null
      if (change.kind !== 'replace') selectedIndex.value = null
      newSelection =
        change.kind === 'apply' ? { image: updated, index: annotations.value.length } : undefined
      updatedPreview = true
      emit('edit', updated)
    }
  } catch (failure) {
    if (isCurrent(image)) error.value = toolboxError(failure, '无法应用标注，请重试。')
  } finally {
    if (mounted) {
      if (!updatedPreview) replacement.value = null
      editing.value = false
    }
  }
}

async function output(action: OutputAction) {
  if (busy.value || !imageUrl.value || !props.pngSupported) return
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
  if (busy.value || !imageUrl.value) return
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

function openOcr() {
  if (busy.value || !imageUrl.value) return
  activeTool.value = null
  selectedIndex.value = null
  textPoint.value = null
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
  if (event.isComposing) return
  if (event.key === 'Escape') {
    if (textPoint.value) {
      if (!editing.value) {
        textPoint.value = null
        if (selectedIndex.value !== null) pickAnnotation(selectedIndex.value)
      }
    } else if (gesture.value) gesture.value = null
    else if (replacement.value) return
    else if (selectedIndex.value !== null) selectedIndex.value = null
    else if (ocrOpen.value) closeOcr()
    else if (jobPending.value) void job.cancel()
    else if (!busy.value) emit('close')
    event.preventDefault()
    return
  }
  if (
    textPending.value ||
    (event.target instanceof HTMLElement &&
      event.target.matches('input, textarea, select, [contenteditable]'))
  )
    return
  if (event.ctrlKey && event.key.toLowerCase() === 'z') {
    event.preventDefault()
    void apply({ kind: event.shiftKey ? 'redo' : 'undo' })
  }
}

onMounted(() => {
  mounted = true
  window.addEventListener('keydown', handleKey)
  window.addEventListener('wheel', handleSizeWheel, { capture: true, passive: false })
})

onUnmounted(() => {
  mounted = false
  window.clearTimeout(replacementTimer)
  window.removeEventListener('keydown', handleKey)
  window.removeEventListener('wheel', handleSizeWheel, true)
})
</script>

<template>
  <section class="toolbox-editor" :class="{ 'is-overlay-editor': anchor }" aria-label="截图标注">
    <div class="editor-stage" :aria-busy="loading">
      <div ref="editor-surface" class="editor-surface" :style="surfaceStyle">
        <img
          v-if="imageUrl"
          v-show="!showCleanImage"
          ref="image"
          :src="imageUrl"
          alt="当前成图"
          draggable="false"
        />
        <img
          v-if="showCleanImage && cleanImage"
          :src="cleanImage.src"
          alt="当前标注预览"
          draggable="false"
        />
        <AnnotationPreview v-if="vectorDraft" :mark="vectorDraft" :view-box="viewBox" />
        <MosaicPreview
          v-if="mosaicSource && mosaicDraft"
          :source="mosaicSource"
          :image-width="image.widthPx"
          :image-height="image.heightPx"
          :draft="mosaicDraft"
          :block-size-px="mosaicDraft.blockSizePx"
        />
        <svg
          v-if="imageUrl"
          class="editor-markup"
          :class="{ 'is-drawing': activeTool, 'is-text': activeTool === 'text' }"
          :viewBox="viewBox"
          preserveAspectRatio="none"
          aria-hidden="true"
          @pointerdown="beginDrag"
          @pointermove="moveDrag"
          @pointerup="completeDrag"
          @pointercancel="cancelDrag"
          @lostpointercapture="cancelDrag"
          @dblclick="editSelectedText"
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
            v-if="draftRect && gesture?.tool === 'mosaic'"
            :x="draftRect.x"
            :y="draftRect.y"
            :width="draftRect.width"
            :height="draftRect.height"
            fill="none"
            class="selected-annotation"
            vector-effect="non-scaling-stroke"
          />
          <rect
            v-if="selectedBounds && !textPoint"
            :x="selectedBounds.x"
            :y="selectedBounds.y"
            :width="selectedBounds.width"
            :height="selectedBounds.height"
            class="selected-annotation"
            vector-effect="non-scaling-stroke"
          />
        </svg>
        <span class="editor-dimensions">{{ dimensions }}</span>
        <textarea
          v-if="textPoint"
          ref="text-input"
          v-model="textValue"
          class="editor-text-draft"
          :style="textDraftStyle"
          :readonly="busy"
          rows="1"
          wrap="off"
          maxlength="512"
          spellcheck="false"
          aria-label="标注文字"
          placeholder="输入文字"
          @keydown="handleTextKey"
        />
      </div>
    </div>

    <div ref="toolbar" class="editor-toolbar" :style="toolbarStyle" aria-label="截图工具条">
      <div class="editor-tools" aria-label="标注工具">
        <button
          type="button"
          class="toolbox-button is-icon"
          aria-label="选择已有标注"
          title="选择已有标注"
          :aria-pressed="!activeTool && !ocrOpen"
          :disabled="actionsDisabled"
          @click="chooseSelection"
        >
          <ToolboxIcon name="cursor" />
        </button>
        <button
          v-for="tool in tools"
          :key="tool.id"
          type="button"
          class="toolbox-button is-icon"
          :aria-label="tool.label"
          :title="tool.label"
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
      </div>
      <div class="editor-actions" aria-label="成图操作">
        <button type="button" class="toolbox-button" :disabled="actionsDisabled" @click="openOcr">
          识字
        </button>
        <button type="button" class="toolbox-button" :disabled="actionsDisabled" @click="createPin">
          贴到桌面
        </button>
        <button
          type="button"
          class="toolbox-button"
          :disabled="actionsDisabled || !pngSupported"
          @click="output('saveImage')"
        >
          保存
        </button>
        <button
          type="button"
          class="toolbox-button is-primary"
          :disabled="actionsDisabled || !pngSupported"
          @click="output('copyImage')"
        >
          复制图片
        </button>
        <button
          v-if="anchor"
          type="button"
          class="toolbox-button is-icon"
          title="完成截图"
          aria-label="完成截图"
          :disabled="actionsDisabled"
          @click="emit('finish', image)"
        >
          <ToolboxIcon name="check" />
        </button>
        <button
          type="button"
          class="toolbox-button is-icon"
          title="取消截图"
          aria-label="取消截图"
          :disabled="
            editing || operation !== null || finishing || textPending || Boolean(replacement)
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
        :disabled="busy || Boolean(gesture || replacement)"
        @update:mosaic-mode="changeMosaicMode"
      />
      <div v-if="activity || notice || error || cancelError" class="editor-status">
        <p v-if="error || cancelError" class="toolbox-warning" role="alert">
          {{ error || cancelError }}
        </p>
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
      :result="ocrResult"
      :languages="languages"
      :busy="busy"
      :error="
        ocrError || (!languages.length ? ocrUnavailable || '本机没有可用的离线识字语言资源。' : '')
      "
      @scan="scan"
      @highlight="highlights = $event"
      @copy="copyText"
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
  display: grid;
  min-height: clamp(156px, 38vh, 470px);
  min-width: 0;
  place-items: center;
  padding: 12px;
  overflow: hidden;
  border-radius: 9px;
  background: radial-gradient(ellipse at 48% 25%, #f1ebfc, #e2daee);
}

.editor-surface {
  position: relative;
  box-shadow:
    0 0 0 1px var(--selection),
    0 4px 16px #45364c30;
}

.editor-surface img,
.editor-markup {
  position: absolute;
  inset: 0;
  display: block;
  width: 100%;
  height: 100%;
}

.editor-surface img {
  pointer-events: none;
  user-select: none;
  object-fit: fill;
}

.editor-markup {
  stroke: none;
  touch-action: none;
}

.editor-markup.is-drawing {
  cursor: crosshair;
}

.editor-markup.is-text {
  cursor: text;
}

.editor-text-draft {
  --draft-left: min(var(--draft-x), max(0px, calc(100% - 132px)));
  --draft-min-height: max(32px, 1.6em);
  --draft-top: min(var(--draft-y), max(0px, calc(100% - var(--draft-min-height))));

  position: absolute;
  z-index: 1;
  top: var(--draft-top);
  left: var(--draft-left);
  field-sizing: content;
  width: min(260px, calc(100% - var(--draft-left)));
  min-height: min(100%, var(--draft-min-height));
  max-height: calc(100% - var(--draft-top));
  padding: 2px 4px;
  resize: none;
  overflow: auto;
  border: 0;
  border-radius: 4px;
  outline: 1px dashed var(--selection);
  outline-offset: -1px;
  font-family: 'Microsoft YaHei UI', sans-serif;
  font-weight: 400;
  line-height: 2;
  text-align: left;
  user-select: text;
}

.editor-text-draft::placeholder {
  color: currentcolor;
  font-size: max(12px, 1em);
  opacity: 0.65;
}

.editor-text-draft:focus-visible {
  outline-style: solid;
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

.editor-dimensions {
  position: absolute;
  top: 5px;
  left: 5px;
  padding: 2px 7px;
  border-radius: 6px;
  background: #2d213cda;
  color: white;
  font: 500 12px var(--numbers);
  pointer-events: none;
  white-space: nowrap;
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
  box-shadow: 0 3px 12px #3d26382b;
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
  display: block;
  padding: 0;
  border-radius: 0;
  background: transparent;
}

.is-overlay-editor .editor-surface {
  position: absolute;
  border: none;
  box-shadow:
    0 0 0 2px var(--selection),
    0 0 0 200vmax #19142d8a;
  pointer-events: auto;
}

.is-overlay-editor .editor-toolbar {
  position: absolute;
  z-index: 3;
  pointer-events: auto;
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
