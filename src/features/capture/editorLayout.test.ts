import { expect, it } from 'vite-plus/test'
import { fitEditorLayout } from './editorLayout'

it('keeps an ordinary screenshot in place and centers the toolbar below it', () => {
  const workArea = { x: 0, y: 0, width: 960, height: 600 }
  const anchor = { x: 140, y: 100, width: 420, height: 250 }
  expect(fitEditorLayout(anchor, workArea, { width: 300, height: 44 })).toEqual({
    image: anchor,
    toolbar: { x: 200, y: 358 },
  })
})

it('places the toolbar above the screenshot and inside an offset monitor work area', () => {
  const workArea = { x: -1200, y: 72, width: 960, height: 540 }
  const anchor = { x: -1190, y: 494, width: 200, height: 106 }
  expect(fitEditorLayout(anchor, workArea, { width: 280, height: 60 })).toEqual({
    image: anchor,
    toolbar: { x: -1192, y: 426 },
  })
})

it('keeps the original image when the whole toolbar fits beside it', () => {
  const workArea = { x: 0, y: 0, width: 960, height: 520 }
  const anchor = { x: 60, y: 48, width: 250, height: 438 }
  expect(fitEditorLayout(anchor, workArea, { width: 420, height: 100 })).toEqual({
    image: anchor,
    toolbar: { x: 318, y: 217 },
  })
})

it('fits a near-fullscreen screenshot above the bottom dock without changing its aspect ratio', () => {
  const workArea = { x: 0, y: 0, width: 960, height: 600 }
  const anchor = { x: 0, y: 0, width: 960, height: 600 }
  const { image, toolbar } = fitEditorLayout(anchor, workArea, { width: 480, height: 52 })
  expect(toolbar).toEqual({ x: 240, y: 540 })
  expect(image.x + image.width / 2).toBeCloseTo(480)
  expect(image.y).toBeCloseTo(8)
  expect(image.y + image.height + 8).toBeCloseTo(toolbar.y)
  expect(image.width / image.height).toBeCloseTo(anchor.width / anchor.height)
})

it('reserves the actual multirow toolbar height for a stitched screenshot', () => {
  const workArea = { x: 0, y: 0, width: 960, height: 520 }
  const anchor = { x: 300, y: 8, width: 320, height: 496 }
  const { image, toolbar } = fitEditorLayout(anchor, workArea, { width: 420, height: 120 })
  expect(toolbar.x).toBeCloseTo(250)
  expect(toolbar.y).toBe(392)
  expect(image.x + image.width / 2).toBeCloseTo(460)
  expect(image.y + image.height + 8).toBeCloseTo(toolbar.y)
  expect(image.width / image.height).toBeCloseTo(anchor.width / anchor.height)
  expect(image.height).toBeLessThan(anchor.height)
})

it('does not reserve a bottom strip before the toolbar height is measured', () => {
  const workArea = { x: 0, y: 0, width: 960, height: 600 }
  const anchor = { x: 100, y: 8, width: 760, height: 584 }
  expect(fitEditorLayout(anchor, workArea, { width: 400, height: 0 })).toEqual({
    image: anchor,
    toolbar: { x: 280, y: 592 },
  })
})

it('returns finite, nonnegative image dimensions for invalid or exhausted work areas', () => {
  const invalid = fitEditorLayout(
    { x: Number.NaN, y: Number.POSITIVE_INFINITY, width: 300, height: -5 },
    { x: Number.NaN, y: -20, width: -2, height: Number.POSITIVE_INFINITY },
    { width: Number.POSITIVE_INFINITY, height: Number.NaN },
  )
  expect(invalid).toEqual({
    image: { x: 0, y: -20, width: 0, height: 0 },
    toolbar: { x: 0, y: -20 },
  })

  const crowded = fitEditorLayout(
    { x: 18, y: 28, width: 100, height: 60 },
    { x: 10, y: 20, width: 116, height: 76 },
    { width: 200, height: 100 },
  )
  expect(crowded).toEqual({
    image: { x: 68, y: 28, width: 0, height: 0 },
    toolbar: { x: 18, y: 28 },
  })
})
