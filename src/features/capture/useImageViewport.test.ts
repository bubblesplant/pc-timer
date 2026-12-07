import { expect, it, vi } from 'vite-plus/test'
import { effectScope, nextTick, shallowRef } from 'vue'
import { useImageViewport } from './useImageViewport'

function setupViewport() {
  const image = shallowRef({ assetId: 'capture', revision: 1, widthPx: 1200, heightPx: 800 })
  const toolbarSize = shallowRef({ width: 750, height: 40 })
  const workArea = { x: 0, y: 0, width: 1200, height: 800 }
  const scope = effectScope()
  const viewport = scope.run(() =>
    useImageViewport({
      stage: () => null,
      image: () => image.value,
      anchor: () => workArea,
      workArea: () => workArea,
      toolbarSize: () => toolbarSize.value,
    }),
  )!
  return { image, scope, toolbarSize, viewport }
}

function pointer(x: number, y: number, target: Element) {
  return {
    pointerId: 11,
    clientX: x,
    clientY: y,
    currentTarget: target,
    isPrimary: true,
  } as unknown as PointerEvent
}

it('keeps existing marks under the pointer when their options resize the toolbar', () => {
  const { scope, toolbarSize, viewport } = setupViewport()
  try {
    const before = viewport.imageRect.value
    const home = viewport.restingToolbar.value!
    viewport.keepPlacement()
    toolbarSize.value = { ...toolbarSize.value, height: 104 }

    expect(viewport.imageRect.value).toEqual(before)
    expect(viewport.restingToolbar.value!.y).toBeLessThan(home.y)
    viewport.reset()
    expect(viewport.imageRect.value.height).toBeLessThan(before.height)
  } finally {
    scope.stop()
  }
})

it('pans at the original fit and preserves the frame after an annotation updates', async () => {
  const { image, scope, viewport } = setupViewport()
  const target = {
    setPointerCapture: vi.fn(),
    hasPointerCapture: vi.fn(() => true),
    releasePointerCapture: vi.fn(),
  } as unknown as Element
  try {
    const before = viewport.imageRect.value
    expect(viewport.beginPan(pointer(220, 240, target), true)).toBe(true)
    expect(viewport.completePan(pointer(221, 240, target))).toBe('clicked')
    expect(viewport.imageRect.value).toEqual(before)

    expect(viewport.beginPan(pointer(220, 240, target), true)).toBe(true)
    expect(viewport.completePan(pointer(280, 280, target))).toBe('dragged')
    const moved = { ...before, x: before.x + 60, y: before.y + 40 }
    expect(viewport.imageRect.value).toEqual(moved)
    expect(target.releasePointerCapture).toHaveBeenCalledWith(11)

    image.value = { ...image.value, revision: 2 }
    await nextTick()
    expect(viewport.imageRect.value).toEqual(moved)
    image.value = { ...image.value, assetId: 'new-capture' }
    await nextTick()
    expect(viewport.imageRect.value).toEqual(before)
  } finally {
    scope.stop()
  }
})

it('keeps temporary pan clicks from selecting annotations and still pans without zooming', () => {
  const { scope, viewport } = setupViewport()
  const target = {
    setPointerCapture: vi.fn(),
    hasPointerCapture: vi.fn(() => true),
    releasePointerCapture: vi.fn(),
  } as unknown as Element
  try {
    const before = viewport.imageRect.value
    expect(viewport.beginPan(pointer(180, 240, target), false)).toBe(true)
    expect(viewport.completePan(pointer(181, 242, target))).toBe('released')
    expect(viewport.imageRect.value).toEqual(before)

    expect(viewport.beginPan(pointer(180, 240, target), false)).toBe(true)
    expect(viewport.movePan(pointer(248, 208, target))).toBe(true)
    expect(viewport.completePan(pointer(248, 208, target))).toBe('dragged')
    expect(viewport.imageRect.value).toEqual({ ...before, x: before.x + 68, y: before.y - 32 })
    expect(viewport.panning.value).toBe(false)
  } finally {
    scope.stop()
  }
})
