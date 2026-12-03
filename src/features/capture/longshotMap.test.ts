import type { LongshotSnapshot } from './captureMedia'
import { expect, it } from 'vite-plus/test'
import { fitLongshotMap, longshotViewport } from './longshotMap'

const selection = { width: 600, height: 420 }
const vertical: LongshotSnapshot = {
  longshotId: 'shot-1',
  revision: 5,
  sections: 5,
  widthPx: 600,
  heightPx: 1_100,
  viewportOffsetPx: 680,
  match: 'added',
}

it('maps backward offsets onto the current vertical or horizontal thumbnail', () => {
  expect(
    longshotViewport(vertical, { ...vertical, viewportOffsetPx: 125 }, selection, 'vertical'),
  ).toEqual({ x: 0, y: 125, width: 600, height: 420 })
  const horizontal = { ...vertical, widthPx: 1_100, heightPx: 420, viewportOffsetPx: 325 }
  expect(longshotViewport(horizontal, horizontal, selection, 'horizontal')).toEqual({
    x: 325,
    y: 0,
    width: 600,
    height: 420,
  })
})

it('keeps the marker on the visible part of the map while the next thumbnail loads', () => {
  const advancing = { ...vertical, sections: 6, heightPx: 1_218, viewportOffsetPx: 798 }
  expect(longshotViewport(vertical, advancing, selection, 'vertical')).toEqual({
    x: 0,
    y: 680,
    width: 600,
    height: 420,
  })
  expect(
    longshotViewport(vertical, { ...advancing, viewportOffsetPx: 380 }, selection, 'vertical'),
  ).toEqual({ x: 0, y: 380, width: 600, height: 420 })
})

it('hides the location on an unmatched frame or when the session changes', () => {
  expect(
    longshotViewport(vertical, { ...vertical, viewportOffsetPx: null }, selection, 'vertical'),
  ).toBeNull()
  expect(
    longshotViewport(vertical, { ...vertical, longshotId: 'shot-2' }, selection, 'vertical'),
  ).toBeNull()
})

it('anchors the growing map on its starting edge and fits without stretching', () => {
  const panel = { width: 210, height: 164 }
  const initial = fitLongshotMap(panel, { widthPx: 982, heightPx: 510 }, 'vertical')!
  const longer = fitLongshotMap(panel, { widthPx: 982, heightPx: 1_050 }, 'vertical')!
  expect(initial.y).toBe(0)
  expect(initial.x).toBeCloseTo(0)
  expect(longer.y).toBe(0)
  expect(longer.scale * 1_050).toBeCloseTo(164)
  expect(longer.x * 2 + longer.scale * 982).toBeCloseTo(210)

  const strip = { width: 164, height: 210 }
  const horizontal = fitLongshotMap(strip, { widthPx: 1_050, heightPx: 982 }, 'horizontal')!
  expect(horizontal.x).toBe(0)
  expect(horizontal.scale * 1_050).toBeCloseTo(strip.width)
  expect(horizontal.y * 2 + horizontal.scale * 982).toBeCloseTo(strip.height)
  expect(fitLongshotMap({ ...panel, height: 0 }, vertical, 'vertical')).toBeNull()
})
