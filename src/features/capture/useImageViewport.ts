import type { ImageRef, Point, Rect } from '../toolbox/toolboxApi'
import type { Size } from './geometry'
import { computed, shallowRef, watch } from 'vue'
import { clamp, positionToolbar } from './geometry'
import {
  imageViewportBounds,
  maxImageViewportScale,
  panImageViewport,
  zoomImageViewport,
} from './imageViewport'

interface ViewportOptions {
  stage: () => HTMLElement | null
  image: () => ImageRef
  anchor: () => Rect | undefined
  workArea: () => Rect | undefined
  toolbarSize: () => Size
}

interface PanGesture {
  pointerId: number
  start: Point
  origin: Rect
  moved: boolean
}

function rectStyle({ x, y, width, height }: Rect) {
  return { left: `${x}px`, top: `${y}px`, width: `${width}px`, height: `${height}px` }
}

const workspacePadding = 12
const toolbarGap = 8
const noMovement = { x: 0, y: 0 }

export function useImageViewport(options: ViewportOptions) {
  const stageSize = shallowRef<Size>({ width: 0, height: 0 })
  const frame = shallowRef<Rect | null>(null)
  const pan = shallowRef<PanGesture | null>(null)
  const zoomed = computed(() => frame.value !== null)
  const panning = computed(() => pan.value?.moved ?? false)
  const imageSize = computed(() => ({
    width: options.image().widthPx,
    height: options.image().heightPx,
  }))
  const inlineBounds = computed(() => ({
    x: workspacePadding,
    y: workspacePadding,
    width: Math.max(1, stageSize.value.width - workspacePadding * 2),
    height: Math.max(1, stageSize.value.height - workspacePadding * 2),
  }))
  const initial = computed(() => {
    const anchor = options.anchor()
    if (anchor) return anchor
    const area = inlineBounds.value
    const size = imageSize.value
    const scale = Math.min(
      area.width / size.width,
      area.height / size.height,
      Math.max(1, 200 / size.width),
    )
    const width = size.width * scale
    const height = size.height * scale
    return {
      x: area.x + (area.width - width) / 2,
      y: area.y + (area.height - height) / 2,
      width,
      height,
    }
  })
  const restingToolbar = computed(() => {
    const workArea = options.workArea()
    const anchor = options.anchor()
    const size = options.toolbarSize()
    if (!anchor || !workArea) return undefined
    return { ...positionToolbar(anchor, workArea, size), ...size }
  })
  const zoomToolbar = computed(() => {
    const resting = restingToolbar.value
    const workArea = options.workArea()
    if (!resting || !workArea) return undefined
    const bottom = workArea.y + workArea.height - resting.height - toolbarGap
    return { ...resting, y: Math.max(workArea.y + toolbarGap, bottom) }
  })
  const toolbarStyle = computed(() => {
    const rect = zoomed.value ? zoomToolbar.value : restingToolbar.value
    const workArea = options.workArea()
    if (!rect || !workArea) return undefined
    return {
      left: `${rect.x}px`,
      top: `${rect.y}px`,
      maxWidth: `${Math.max(1, workArea.width - toolbarGap * 2)}px`,
    }
  })
  const viewport = computed(() => {
    const workArea = options.workArea()
    return workArea ? imageViewportBounds(workArea, zoomToolbar.value) : inlineBounds.value
  })
  const imageRect = computed(() =>
    frame.value ? panImageViewport(frame.value, viewport.value, noMovement) : initial.value,
  )
  const aperture = computed(() => {
    const rect = imageRect.value
    if (!zoomed.value) return rect
    const bounds = viewport.value
    const x = Math.max(rect.x, bounds.x)
    const y = Math.max(rect.y, bounds.y)
    return {
      x,
      y,
      width: Math.min(rect.x + rect.width, bounds.x + bounds.width) - x,
      height: Math.min(rect.y + rect.height, bounds.y + bounds.height) - y,
    }
  })
  const apertureStyle = computed(() => rectStyle(aperture.value))
  const surfaceStyle = computed(() => {
    const rect = imageRect.value
    return rectStyle({ ...rect, x: rect.x - aperture.value.x, y: rect.y - aperture.value.y })
  })

  watch(
    options.stage,
    (element, _old, cleanup) => {
      if (!element) return
      const measure = () => {
        const { width, height } = element.getBoundingClientRect()
        stageSize.value = { width, height }
      }
      measure()
      const observer = new ResizeObserver(measure)
      observer.observe(element)
      cleanup(() => observer.disconnect())
    },
    { flush: 'post' },
  )

  watch(
    [
      () => options.image().assetId,
      () => initial.value.x,
      () => initial.value.y,
      () => initial.value.width,
      () => initial.value.height,
    ],
    () => {
      frame.value = null
      pan.value = null
    },
  )

  function zoom(event: WheelEvent) {
    const { deltaY, deltaX, deltaMode, ctrlKey, shiftKey, altKey, metaKey } = event
    if (ctrlKey || shiftKey || altKey || metaKey || !deltaY || Math.abs(deltaY) <= Math.abs(deltaX))
      return
    const stage = options.stage()?.getBoundingClientRect()
    if (!stage) return
    event.preventDefault()
    if (pan.value) return
    const divisor = deltaMode === 1 ? 3 : deltaMode === 2 ? 1 : 100
    const base = initial.value
    const next = zoomImageViewport(
      base,
      imageRect.value,
      viewport.value,
      { x: event.clientX - stage.x, y: event.clientY - stage.y },
      clamp(-deltaY / divisor, -3, 3),
      maxImageViewportScale(base, imageSize.value),
    )
    frame.value = next === base ? null : next
  }

  function beginPan(event: PointerEvent) {
    if (!zoomed.value || pan.value) return false
    const target = event.currentTarget as SVGElement
    target.setPointerCapture(event.pointerId)
    pan.value = {
      pointerId: event.pointerId,
      start: { x: event.clientX, y: event.clientY },
      origin: imageRect.value,
      moved: false,
    }
    return true
  }

  function movePan(event: PointerEvent) {
    const current = pan.value
    if (!current || event.pointerId !== current.pointerId) return false
    const delta = { x: event.clientX - current.start.x, y: event.clientY - current.start.y }
    if (current.moved || Math.hypot(delta.x, delta.y) >= 3) {
      if (!current.moved) pan.value = { ...current, moved: true }
      frame.value = panImageViewport(current.origin, viewport.value, delta)
    }
    return true
  }

  function completePan(event: PointerEvent) {
    if (!movePan(event)) return undefined
    const moved = pan.value?.moved
    pan.value = null
    return moved ? 'dragged' : 'clicked'
  }

  function cancelPan(event?: PointerEvent) {
    if (!pan.value || (event && event.pointerId !== pan.value.pointerId)) return false
    pan.value = null
    return true
  }

  return {
    imageRect,
    apertureStyle,
    surfaceStyle,
    toolbarStyle,
    zoomed,
    panning,
    zoom,
    beginPan,
    movePan,
    completePan,
    cancelPan,
  }
}
