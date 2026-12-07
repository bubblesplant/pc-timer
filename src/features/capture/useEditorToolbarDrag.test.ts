import type { EffectScope } from 'vue'
import type { Point, Rect } from '../toolbox/toolboxApi'
import { afterEach, expect, it, vi } from 'vite-plus/test'
import { effectScope, shallowRef } from 'vue'
import { useEditorToolbarDrag } from './useEditorToolbarDrag'

const scopes: EffectScope[] = []

afterEach(() => {
  for (const scope of scopes.splice(0)) scope.stop()
})

function setup() {
  const area = shallowRef<Rect | undefined>({ x: 20, y: 40, width: 300, height: 200 })
  const resting = shallowRef<Point | undefined>({ x: 100, y: 140 })
  const size = shallowRef({ width: 100, height: 40 })
  const captured = new Set<number>()
  const target = {
    setPointerCapture: vi.fn((id: number) => captured.add(id)),
    hasPointerCapture: (id: number) => captured.has(id),
    releasePointerCapture: vi.fn((id: number) => captured.delete(id)),
  }
  const scope = effectScope()
  scopes.push(scope)
  const toolbar = scope.run(() =>
    useEditorToolbarDrag(
      () => area.value,
      () => resting.value,
      () => size.value,
    ),
  )!

  function pointer(clientX = 400, clientY = 400, options: Partial<PointerEvent> = {}) {
    return {
      button: 0,
      isPrimary: true,
      pointerId: 17,
      currentTarget: target,
      clientX,
      clientY,
      preventDefault: vi.fn(),
      ...options,
    } as unknown as PointerEvent
  }

  return { area, resting, size, captured, target, scope, toolbar, pointer }
}

function keyboard(key: string, options: Partial<KeyboardEvent> = {}) {
  return { key, preventDefault: vi.fn(), ...options } as KeyboardEvent
}

it('clamps the resting toolbar to the stage work area with a margin', () => {
  const { area, resting, toolbar } = setup()

  expect(toolbar.style.value).toEqual({ left: '100px', top: '140px', maxWidth: '284px' })
  resting.value = { x: -80, y: 800 }
  expect(toolbar.style.value).toEqual({ left: '28px', top: '192px', maxWidth: '284px' })
  area.value = undefined
  expect(toolbar.style.value).toBeUndefined()
})

it('prevents the default pointer action without locking a click in place', () => {
  const { resting, target, toolbar, pointer } = setup()
  const down = pointer()

  expect(toolbar.begin(down)).toBe(true)
  expect(down.preventDefault).toHaveBeenCalledOnce()
  expect(target.setPointerCapture).toHaveBeenCalledWith(17)
  expect(toolbar.move(pointer(402, 402))).toBe(true)
  expect(toolbar.dragging.value).toBe(false)
  expect(toolbar.complete(pointer(402, 402))).toBe(true)
  expect(target.releasePointerCapture).toHaveBeenCalledWith(17)

  resting.value = { x: 160, y: 150 }
  expect(toolbar.style.value).toMatchObject({ left: '160px', top: '150px' })
})

it('drags to any edge and gives the manual position priority until reset', () => {
  const { resting, toolbar, pointer } = setup()

  toolbar.begin(pointer())
  expect(toolbar.move(pointer(999, 999, { pointerId: 18 }))).toBe(false)
  expect(toolbar.dragging.value).toBe(false)

  toolbar.move(pointer(-500, -500))
  expect(toolbar.dragging.value).toBe(true)
  expect(toolbar.style.value).toMatchObject({ left: '28px', top: '48px' })
  toolbar.complete(pointer(999, 999))
  expect(toolbar.dragging.value).toBe(false)
  expect(toolbar.style.value).toMatchObject({ left: '212px', top: '192px' })

  resting.value = { x: 130, y: 110 }
  expect(toolbar.style.value).toMatchObject({ left: '212px', top: '192px' })
  toolbar.reset()
  expect(toolbar.style.value).toMatchObject({ left: '130px', top: '110px' })
})

it('reflows a manual position when the work area shrinks or the toolbar grows', () => {
  const { area, size, toolbar, pointer } = setup()

  toolbar.begin(pointer())
  toolbar.complete(pointer(999, 999))
  area.value = { x: 24, y: 50, width: 180, height: 160 }
  expect(toolbar.style.value).toEqual({ left: '96px', top: '162px', maxWidth: '164px' })

  size.value = { width: 164, height: 80 }
  expect(toolbar.style.value).toEqual({ left: '32px', top: '122px', maxWidth: '164px' })
})

it('restores the prior position when the drag loses pointer capture', () => {
  const { captured, target, toolbar, pointer } = setup()
  toolbar.nudge(keyboard('ArrowRight'))
  toolbar.begin(pointer())
  toolbar.move(pointer(450, 450))

  expect(toolbar.cancel(pointer(450, 450, { pointerId: 18 }))).toBe(false)
  expect(toolbar.dragging.value).toBe(true)
  captured.delete(17)
  expect(toolbar.cancel(pointer(450, 450))).toBe(true)
  expect(toolbar.dragging.value).toBe(false)
  expect(target.releasePointerCapture).not.toHaveBeenCalled()
  expect(toolbar.style.value).toMatchObject({ left: '101px', top: '140px' })
})

it('releases the active pointer when the layout becomes unavailable or scope stops', () => {
  const { resting, scope, target, toolbar, pointer } = setup()
  toolbar.begin(pointer())
  toolbar.move(pointer(403, 400))
  expect(toolbar.dragging.value).toBe(true)

  resting.value = undefined
  expect(toolbar.style.value).toBeUndefined()
  expect(toolbar.dragging.value).toBe(false)
  expect(target.releasePointerCapture).toHaveBeenCalledTimes(1)
  expect(toolbar.complete(pointer(450, 450))).toBe(false)

  resting.value = { x: 100, y: 140 }
  toolbar.begin(pointer())
  scope.stop()
  expect(target.releasePointerCapture).toHaveBeenCalledTimes(2)
  expect(toolbar.style.value).toBeUndefined()
  expect(toolbar.begin(pointer())).toBe(false)
})

it('nudges by one pixel or ten with Shift and respects the work area', () => {
  const { resting, toolbar } = setup()
  resting.value = { x: 31, y: 140 }
  const arrow = keyboard('ArrowLeft', { shiftKey: true })
  const shortcut = keyboard('ArrowDown', { ctrlKey: true })

  expect(toolbar.nudge(arrow)).toBe(true)
  expect(arrow.preventDefault).toHaveBeenCalledOnce()
  expect(toolbar.nudge(shortcut)).toBe(false)
  expect(shortcut.preventDefault).not.toHaveBeenCalled()
  toolbar.nudge(keyboard('ArrowUp'))
  expect(toolbar.style.value).toMatchObject({ left: '28px', top: '139px' })
})

it('does not start on a secondary pointer or if pointer capture fails', () => {
  const { target, toolbar, pointer } = setup()
  expect(toolbar.begin(pointer(400, 400, { button: 2 }))).toBe(false)
  expect(toolbar.begin(pointer(400, 400, { isPrimary: false }))).toBe(false)
  expect(target.setPointerCapture).not.toHaveBeenCalled()

  target.setPointerCapture.mockImplementationOnce(() => {
    throw new Error('Pointer already released')
  })
  expect(toolbar.begin(pointer())).toBe(false)
  expect(toolbar.move(pointer(440, 440))).toBe(false)
  expect(toolbar.dragging.value).toBe(false)
})
