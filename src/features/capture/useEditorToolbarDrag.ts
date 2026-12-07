import type { Point, Rect } from '../toolbox/toolboxApi'
import type { Size } from './geometry'
import { computed, onScopeDispose, ref, shallowRef, watch } from 'vue'
import { clamp } from './geometry'

interface ToolbarGesture {
  pointerId: number
  target: Element
  start: Point
  origin: Point
  position?: Point
}

const toolbarGap = 8
const dragThreshold = 3

function inset(length: number) {
  return Math.min(toolbarGap, Math.max(0, (length - 1) / 2))
}

function constrain(point: Point, limits: Rect): Point {
  return {
    x: clamp(point.x, limits.x, limits.x + limits.width),
    y: clamp(point.y, limits.y, limits.y + limits.height),
  }
}

function keyOffset(key: string, step: number): Point | undefined {
  switch (key) {
    case 'ArrowLeft':
      return { x: -step, y: 0 }
    case 'ArrowRight':
      return { x: step, y: 0 }
    case 'ArrowUp':
      return { x: 0, y: -step }
    case 'ArrowDown':
      return { x: 0, y: step }
    default:
      return undefined
  }
}

export function useEditorToolbarDrag(
  area: () => Rect | undefined,
  resting: () => Point | undefined,
  size: () => Size,
) {
  const scopeActive = ref(true)
  const manual = shallowRef<Point>()
  const gesture = shallowRef<ToolbarGesture>()
  const layout = computed(() => {
    if (!scopeActive.value) return undefined
    const available = area()
    const home = resting()
    if (!available || !home || available.width <= 0 || available.height <= 0) return undefined

    const toolbar = size()
    const insetX = inset(available.width)
    const insetY = inset(available.height)
    const maxWidth = available.width - insetX * 2
    const limits = {
      x: available.x + insetX,
      y: available.y + insetY,
      width: Math.max(0, maxWidth - toolbar.width),
      height: Math.max(0, available.height - insetY * 2 - toolbar.height),
    }
    return { home, limits, maxWidth }
  })
  const position = computed(() => {
    const current = layout.value
    if (!current) return undefined
    return constrain(gesture.value?.position ?? manual.value ?? current.home, current.limits)
  })
  const style = computed(() => {
    const point = position.value
    const current = layout.value
    if (!point || !current) return undefined
    return { left: `${point.x}px`, top: `${point.y}px`, maxWidth: `${current.maxWidth}px` }
  })
  const dragging = computed(() => Boolean(gesture.value?.position))

  function begin(event: PointerEvent) {
    const origin = position.value
    const target = event.currentTarget as Element | null
    if (!origin || gesture.value || event.button !== 0 || !event.isPrimary || !target) return false
    event.preventDefault()
    try {
      target.setPointerCapture(event.pointerId)
    } catch {
      return false
    }
    gesture.value = {
      pointerId: event.pointerId,
      target,
      start: { x: event.clientX, y: event.clientY },
      origin,
    }
    return true
  }

  function move(event: PointerEvent) {
    const current = gesture.value
    if (!current || event.pointerId !== current.pointerId) return false
    event.preventDefault()
    const deltaX = event.clientX - current.start.x
    const deltaY = event.clientY - current.start.y
    if (current.position || Math.hypot(deltaX, deltaY) >= dragThreshold) {
      gesture.value = {
        ...current,
        position: { x: current.origin.x + deltaX, y: current.origin.y + deltaY },
      }
    }
    return true
  }

  function cancel(event?: PointerEvent) {
    const current = gesture.value
    if (!current || (event && event.pointerId !== current.pointerId)) return false
    gesture.value = undefined
    if (current.target.hasPointerCapture(current.pointerId)) {
      try {
        current.target.releasePointerCapture(current.pointerId)
      } catch {
        return true
      }
    }
    return true
  }

  function complete(event: PointerEvent) {
    if (!move(event)) return false
    if (gesture.value?.position) manual.value = position.value
    return cancel()
  }

  function reset() {
    cancel()
    manual.value = undefined
  }

  function nudge(event: KeyboardEvent) {
    const current = layout.value
    const point = position.value
    if (!current || !point || gesture.value || event.altKey || event.ctrlKey || event.metaKey)
      return false

    const offset = keyOffset(event.key, event.shiftKey ? 10 : 1)
    if (!offset) return false

    event.preventDefault()
    const next = constrain({ x: point.x + offset.x, y: point.y + offset.y }, current.limits)
    if (next.x !== point.x || next.y !== point.y) manual.value = next
    return true
  }

  watch(
    () => Boolean(layout.value),
    (available) => {
      if (!available) cancel()
    },
    { flush: 'sync' },
  )
  onScopeDispose(() => {
    scopeActive.value = false
    reset()
  })

  return { style, dragging, begin, move, complete, cancel, reset, nudge }
}
