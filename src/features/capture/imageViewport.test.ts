import { expect, it } from 'vite-plus/test'
import {
  imageViewportBounds,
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

it('supports small wheel increments and returns to the original fit after reversing them', () => {
  const initial = { x: 44, y: 60, width: 400, height: 200 }
  const viewport = { x: 0, y: 0, width: 800, height: 600 }
  const pointer = { x: 200, y: 100 }
  const zoomed = zoomImageViewport(initial, initial, viewport, pointer, 0.5, 4)
  expect(zoomed.width).toBeCloseTo(initial.width * Math.sqrt(1.25))
  expect(zoomImageViewport(initial, zoomed, viewport, pointer, -0.5, 4)).toBe(initial)
})

it('limits zoom at a work area edge without exposing a gap along the larger dimension', () => {
  const viewport = { x: 40, y: 80, width: 300, height: 260 }
  const initial = { x: 40, y: 100, width: 160, height: 240 }
  const zoomed = zoomImageViewport(initial, initial, viewport, { x: 80, y: 120 }, 1, 4)
  expect(zoomed).toEqual({ x: 40, y: 80, width: 200, height: 300 })
})

it('limits zoom and restores the original fitted placement at minimum scale', () => {
  const image = { width: 831, height: 6_072 }
  const viewport = { x: 14, y: 28, width: 960, height: 720 }
  const initial = { x: 446, y: 34, width: (image.width * 700) / image.height, height: 700 }
  const pointer = { x: 500, y: 380 }
  const maxScale = maxImageViewportScale(initial, image)
  const zoomed = zoomImageViewport(initial, initial, viewport, pointer, 50, maxScale)
  expect(zoomed.width).toBeCloseTo(image.width * 2)
  expect(zoomed.height).toBeCloseTo(image.height * 2)
  expect(zoomImageViewport(initial, zoomed, viewport, pointer, 1, maxScale)).toEqual(zoomed)
  expect(zoomImageViewport(initial, zoomed, viewport, pointer, -50, maxScale)).toBe(initial)
  expect(maxImageViewportScale(initial, { width: 64, height: 64 })).toBe(2)
})

it('allows both ends of a large image to reach either edge of the available work area', () => {
  const viewport = { x: 30, y: 86, width: 300, height: 420 }
  const image = { x: 18, y: 26, width: 760, height: 820 }
  expect(panImageViewport(image, viewport, { x: 9_000, y: 9_000 })).toEqual({
    ...image,
    x: 30,
    y: 86,
  })
  expect(panImageViewport(image, viewport, { x: -9_000, y: -9_000 })).toEqual({
    ...image,
    x: -430,
    y: -314,
  })
})

it('keeps a narrow longshot fully visible horizontally while allowing vertical panning', () => {
  const viewport = { x: 14, y: 28, width: 960, height: 720 }
  const image = { x: 436, y: -50, width: 280, height: 1_600 }
  expect(panImageViewport(image, viewport, { x: -8_000, y: 8_000 })).toEqual({
    ...image,
    x: 14,
    y: 28,
  })
  expect(panImageViewport(image, viewport, { x: 8_000, y: -8_000 })).toEqual({
    ...image,
    x: 694,
    y: -852,
  })
})

it('excludes the toolbar from the view and respects the work area offset', () => {
  const workArea = { x: 14, y: 28, width: 960, height: 720 }
  expect(imageViewportBounds(workArea, { x: 200, y: 685, width: 480, height: 40 })).toEqual({
    ...workArea,
    height: 649,
  })
  expect(imageViewportBounds(workArea, { x: 200, y: 34, width: 480, height: 40 })).toEqual({
    ...workArea,
    y: 82,
    height: 666,
  })
  expect(imageViewportBounds(workArea, { x: 200, y: 748, width: 480, height: 40 })).toBe(workArea)
})

it('keeps a positive viewport when a toolbar straddles the work area boundary', () => {
  const workArea = { x: 14, y: 28, width: 960, height: 720 }
  expect(imageViewportBounds(workArea, { x: 200, y: 14, width: 480, height: 40 })).toEqual({
    ...workArea,
    y: 62,
    height: 686,
  })
  expect(imageViewportBounds(workArea, { x: 200, y: 725, width: 480, height: 40 })).toEqual({
    ...workArea,
    height: 689,
  })
})
