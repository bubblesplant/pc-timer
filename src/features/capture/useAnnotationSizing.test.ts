import type { Annotation } from '../toolbox/toolboxApi'
import { expect, it, vi } from 'vite-plus/test'
import { annotationBounds } from './annotationGeometry'
import { useAnnotationSizing, useWheelSteps } from './useAnnotationSizing'

function wheel(deltaY: number, options: Partial<WheelEvent> = {}) {
  return {
    ctrlKey: false,
    shiftKey: false,
    deltaMode: 0,
    deltaX: 0,
    deltaY,
    timeStamp: 0,
    DOM_DELTA_PIXEL: 0,
    preventDefault: vi.fn(),
    ...options,
  } as WheelEvent
}

it('increases on wheel up and decreases on wheel down', () => {
  const readWheel = useWheelSteps()
  const up = wheel(-120)
  const down = wheel(120)

  expect(readWheel(up, 'strokeWidth')).toBe(1)
  expect(readWheel(down, 'strokeWidth')).toBe(-1)
  expect(up.preventDefault).toHaveBeenCalledOnce()
  expect(down.preventDefault).toHaveBeenCalledOnce()
})

it('cancels small reversals before producing a wheel step', () => {
  const readWheel = useWheelSteps()

  expect(readWheel(wheel(-20), 'strokeWidth')).toBe(0)
  expect(readWheel(wheel(5), 'strokeWidth')).toBe(0)
  expect(readWheel(wheel(-5), 'strokeWidth')).toBe(0)
  expect(readWheel(wheel(-4), 'strokeWidth')).toBe(1)
  expect(readWheel(wheel(1), 'strokeWidth')).toBe(0)
})

it('ignores horizontal, Ctrl, and Shift wheel gestures without consuming them', () => {
  const readWheel = useWheelSteps()
  const ignored = [
    wheel(-120, { deltaX: 240 }),
    wheel(-120, { ctrlKey: true }),
    wheel(-120, { shiftKey: true }),
  ]

  for (const event of ignored) {
    expect(readWheel(event, 'strokeWidth')).toBe(0)
    expect(event.preventDefault).not.toHaveBeenCalled()
  }
})

it('changes only the stroke width when adjusting that setting', () => {
  const { adjustSize, strokeWidth, fontSize, brushWidth, blockSize } = useAnnotationSizing()

  adjustSize('strokeWidth', 1)
  expect(strokeWidth.value).toBe(6)
  adjustSize('strokeWidth', -1)
  expect(strokeWidth.value).toBe(4)
  expect([fontSize.value, brushWidth.value, blockSize.value]).toEqual([24, 36, 13])
})

it('keeps the selection bounds fixed when thickening a rectangle, arrow, or pen', () => {
  const stroke = { widthPx: 4, color: '#7746C6FF' }
  const start = { x: 10, y: 12 }
  const end = { x: 50, y: 32 }
  const marks: Extract<Annotation, { stroke: typeof stroke }>[] = [
    { kind: 'rectangle', bounds: { ...start, width: 40, height: 20 }, stroke },
    { kind: 'arrow', start, end, stroke },
    { kind: 'pen', points: [start, end], stroke },
  ]

  for (const mark of marks) {
    const thicker = { ...mark, stroke: { ...stroke, widthPx: 64 } }
    expect(annotationBounds(thicker)).toEqual(annotationBounds(mark))
  }
})
