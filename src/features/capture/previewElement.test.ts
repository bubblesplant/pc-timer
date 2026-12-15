import { expect, it } from 'vite-plus/test'
import { previewHeight, previewWidth } from './previewElement'

it('reads dimensions from image natural size and canvas backing size', () => {
  const image = {
    naturalWidth: 640,
    naturalHeight: 480,
    width: 320,
    height: 240,
  } as HTMLImageElement
  const canvas = { width: 800, height: 600 } as HTMLCanvasElement
  expect(previewWidth(image)).toBe(640)
  expect(previewHeight(image)).toBe(480)
  expect(previewWidth(canvas)).toBe(800)
  expect(previewHeight(canvas)).toBe(600)
})
