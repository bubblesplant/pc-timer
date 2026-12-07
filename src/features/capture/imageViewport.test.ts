import { expect, it } from 'vite-plus/test'
import {
  clipImageViewport,
  maxImageViewportScale,
  panImageViewport,
  zoomImageViewport,
} from './imageViewport'

it('keeps the image point under the mouse when a wheel step is not constrained by an edge', () => {
  const initial = { x: 80, y: 100, width: 120, height: 200 }
  const viewport = { x: 0, y: 0, width: 900, height: 700 }
  const pointer = { x: 110, y: 230 }
  const zoomed = zoomImageViewport(initial, initial, viewport, pointer, 1, 4)
  expect(zoomed.width).toBe(150)
  expect(zoomed.height).toBe(250)
  expect((pointer.x - zoomed.x) / zoomed.width).toBeCloseTo(0.25)
  expect((pointer.y - zoomed.y) / zoomed.height).toBeCloseTo(0.65)
  expect(initial).toEqual({ x: 80, y: 100, width: 120, height: 200 })
})

it('supports small wheel increments and preserves the pointer when reversing them', () => {
  const initial = { x: 44, y: 60, width: 400, height: 200 }
  const viewport = { x: 0, y: 0, width: 800, height: 600 }
  const pointer = { x: 200, y: 100 }
  const zoomed = zoomImageViewport(initial, initial, viewport, pointer, 0.5, 4)
  expect(zoomed.width).toBeCloseTo(initial.width * Math.sqrt(1.25))
  const restored = zoomImageViewport(initial, zoomed, viewport, pointer, -0.5, 4)
  expect(restored.width).toBeCloseTo(initial.width)
  expect(restored.height).toBeCloseTo(initial.height)
  expect(restored.x).toBeCloseTo(initial.x)
  expect(restored.y).toBeCloseTo(initial.y)
})

it('zooms out from the fitted size without drifting away from the mouse', () => {
  const viewport = { x: 40, y: 80, width: 300, height: 260 }
  const initial = { x: 40, y: 100, width: 160, height: 240 }
  const pointer = { x: 80, y: 120 }
  const zoomed = zoomImageViewport(initial, initial, viewport, pointer, -1, 4)
  expect(zoomed).toEqual({ x: 48, y: 104, width: 128, height: 192 })
})

it('bounds longshot zoom below the fitted size and up to twice the source resolution', () => {
  const image = { width: 831, height: 6_072 }
  const viewport = { x: 14, y: 28, width: 960, height: 720 }
  const initial = { x: 446, y: 34, width: (image.width * 700) / image.height, height: 700 }
  const pointer = { x: 500, y: 380 }
  const maxScale = maxImageViewportScale(initial, image)
  const zoomed = zoomImageViewport(initial, initial, viewport, pointer, 50, maxScale)
  expect(zoomed.width).toBeCloseTo(image.width * 2)
  expect(zoomed.height).toBeCloseTo(image.height * 2)
  expect(zoomImageViewport(initial, zoomed, viewport, pointer, 1, maxScale)).toEqual(zoomed)
  const smallest = zoomImageViewport(initial, zoomed, viewport, pointer, -50, maxScale)
  expect(smallest.width).toBeCloseTo(initial.width / 4)
  expect(smallest.height).toBe(initial.height / 4)
  expect(zoomImageViewport(initial, smallest, viewport, pointer, -1, maxScale)).toEqual(smallest)
  expect(maxImageViewportScale(initial, { width: 64, height: 64 })).toBe(2)
})

it('lets an unzoomed full-width image move without changing its size', () => {
  const image = { x: 60, y: 100, width: 600, height: 200 }
  const viewport = { x: 60, y: 80, width: 600, height: 600 }
  expect(panImageViewport(image, viewport, { x: -100, y: 80 })).toEqual({
    ...image,
    x: -40,
    y: 180,
  })
})

it('leaves a visible area to grab when a large image is dragged to either edge', () => {
  const viewport = { x: 30, y: 86, width: 300, height: 420 }
  const image = { x: 18, y: 26, width: 760, height: 820 }
  const lower = panImageViewport(image, viewport, { x: 9_000, y: 9_000 })
  const upper = panImageViewport(image, viewport, { x: -9_000, y: -9_000 })
  expect(clipImageViewport(lower, viewport)).toEqual({
    x: 282,
    y: 458,
    width: 48,
    height: 48,
  })
  expect(clipImageViewport(upper, viewport)).toEqual({
    x: 30,
    y: 86,
    width: 48,
    height: 48,
  })
})

it('keeps a tiny longshot fully visible along its narrow axis when dragged', () => {
  const viewport = { x: 14, y: 28, width: 960, height: 720 }
  const image = { x: 436, y: -50, width: 24, height: 1_600 }
  expect(panImageViewport(image, viewport, { x: -8_000, y: 8_000 })).toEqual({
    ...image,
    x: 14,
    y: 700,
  })
  expect(panImageViewport(image, viewport, { x: 8_000, y: -8_000 })).toEqual({
    ...image,
    x: 950,
    y: -1_524,
  })
})

it('clips the visible surface to the offset work area without changing image coordinates', () => {
  const viewport = { x: 14, y: 28, width: 960, height: 720 }
  const image = { x: -24, y: 10, width: 300, height: 980 }
  expect(clipImageViewport(image, viewport)).toEqual({
    x: 14,
    y: 28,
    width: 262,
    height: 720,
  })
  expect(image).toEqual({ x: -24, y: 10, width: 300, height: 980 })
})
