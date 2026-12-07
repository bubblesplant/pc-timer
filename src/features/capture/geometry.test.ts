import { expect, it } from 'vite-plus/test'
import {
  clientToImage,
  clientToScreen,
  fitCaptureImage,
  rectBetween,
  screenToClient,
} from './geometry'

it('maps CSS selection in reverse drag direction on a negatively positioned high-DPI monitor', () => {
  const monitor = { x: -2560, y: 108, width: 2560, height: 1440 }
  const viewport = { width: 1280, height: 720 }
  const start = clientToScreen({ x: 382, y: 125 }, monitor, viewport)
  const end = clientToScreen({ x: 162, y: 75 }, monitor, viewport)
  expect(start).toEqual({ x: -1796, y: 358 })
  const selection = rectBetween(start, end)
  expect(selection).toEqual({ x: -2236, y: 258, width: 440, height: 100 })
  expect(screenToClient(selection, monitor, viewport)).toEqual({
    x: 162,
    y: 75,
    width: 220,
    height: 50,
  })
})

it('clamps an annotation gesture to the original image edges', () => {
  const bounds = { x: 75, y: 60, width: 150, height: 100 }
  const image = { width: 600, height: 400 }
  expect(clientToImage({ x: 150, y: 85 }, bounds, image)).toEqual({ x: 300, y: 100 })
  expect(clientToImage({ x: 55, y: 180 }, bounds, image)).toEqual({ x: 0, y: 400 })
})

it('fits a stitched image in the work area without squeezing it into the original selection', () => {
  const workArea = { x: 0, y: 28, width: 960, height: 492 }
  const selection = { x: 80, y: 65, width: 280, height: 180 }
  const image = { width: 560, height: 1_120 }
  const anchor = fitCaptureImage(image, selection, workArea, 0.5)
  expect(anchor.height / anchor.width).toBe(2)
  expect(anchor.height).toBeGreaterThan(selection.height)
  expect(anchor.y).toBeGreaterThanOrEqual(workArea.y)
  expect(anchor.y + anchor.height).toBe(workArea.y + workArea.height - 8)
})
