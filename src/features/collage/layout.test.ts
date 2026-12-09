import type { LayoutSettings } from './layout'
import { expect, it } from 'vite-plus/test'
import {
  alignPlacements,
  distributePlacements,
  gridPlacements,
  resizePlacement,
  snapTranslation,
} from './freeLayout'
import { calculateLayout, gapKey } from './layout'

const images = [
  { id: 'first', widthPx: 100, heightPx: 60 },
  { id: 'second', widthPx: 80, heightPx: 40 },
]
const settings: LayoutSettings = {
  mode: 'horizontal',
  alignment: 'center',
  gap: 12,
  individualGaps: null,
  padding: { top: 8, right: 8, bottom: 8, left: 8 },
  fixedWidth: null,
  fixedHeight: null,
  free: {},
}

it('builds the 208 × 76 horizontal collage at original pixels', () => {
  const result = calculateLayout(images, settings)
  expect(result).toMatchObject({ width: 208, height: 76, issue: null })
  expect(result.layers).toEqual([
    { id: 'first', rect: { x: 8, y: 8, width: 100, height: 60 } },
    { id: 'second', rect: { x: 120, y: 18, width: 80, height: 40 } },
  ])
})

it('uses independent margins, current order, and the gap belonging to adjacent images', () => {
  const result = calculateLayout([...images].reverse(), {
    ...settings,
    mode: 'vertical',
    alignment: 'end',
    individualGaps: { [gapKey('first', 'second')]: 5, [gapKey('second', 'first')]: 20 },
    padding: { top: 2, right: 3, bottom: 7, left: 11 },
  })
  expect(result).toMatchObject({ width: 114, height: 129 })
  expect(result.layers).toEqual([
    { id: 'second', rect: { x: 31, y: 2, width: 80, height: 40 } },
    { id: 'first', rect: { x: 11, y: 62, width: 100, height: 60 } },
  ])
  expect(result.gaps[0].rect).toEqual({ x: 11, y: 42, width: 100, height: 20 })
})

it('fits a fixed width or both fixed dimensions without scaling margins and gaps', () => {
  const wider = calculateLayout(images, { ...settings, fixedWidth: 388 })
  expect(wider).toMatchObject({ width: 388, height: 136, scale: 2, issue: null })
  expect(wider.layers[1].rect).toEqual({ x: 220, y: 28, width: 160, height: 80 })

  const limited = calculateLayout(images, { ...settings, fixedWidth: 388, fixedHeight: 46 })
  expect(limited).toMatchObject({ width: 388, height: 46, scale: 0.5, issue: null })
  expect(limited.layers[1].rect).toEqual({ x: 70, y: 13, width: 40, height: 20 })

  const heightOnly = calculateLayout(images, { ...settings, fixedHeight: 46 })
  expect(heightOnly).toMatchObject({ width: 118, height: 46, scale: 0.5, issue: null })
  expect(calculateLayout(images, { ...settings, fixedWidth: 20 }).issue).toBe('too-small')
  expect(calculateLayout(images, { ...settings, fixedWidth: 6000, fixedHeight: 6000 }).issue).toBe(
    'too-large',
  )
})

it('normalizes free offsets and draws the top of the source list last', () => {
  const result = calculateLayout(images, {
    ...settings,
    mode: 'free',
    free: {
      first: { x: -20, y: 10, width: 100, height: 60 },
      second: { x: 15, y: -5, width: 80, height: 40 },
    },
  })
  expect(result).toMatchObject({ width: 131, height: 91, translation: { x: 28, y: 13 } })
  expect(result.layers).toEqual([
    { id: 'second', rect: { x: 43, y: 8, width: 80, height: 40 } },
    { id: 'first', rect: { x: 8, y: 23, width: 100, height: 60 } },
  ])
})

it('keeps proportions during free resize and snaps a group to nearby edges', () => {
  const moving = { x: 0, y: 0, width: 100, height: 60 }
  expect(resizePlacement(moving, 'se', 50, 30)).toEqual({ x: 0, y: 0, width: 150, height: 90 })
  expect(resizePlacement(moving, 'w', -50, 0)).toEqual({ x: -50, y: -15, width: 150, height: 90 })
  expect(
    snapTranslation(moving, [{ x: 120, y: 30, width: 80, height: 40 }], { x: 17, y: 28 }, 4),
  ).toEqual({ x: 20, y: 30, guides: { x: 120, y: 30 } })
})

it('aligns, evenly distributes and grids free images without changing their dimensions', () => {
  const placements = {
    first: { x: 10, y: 20, width: 15, height: 20 },
    second: { x: 55, y: 65, width: 30, height: 12 },
    third: { x: 120, y: 140, width: 40, height: 35 },
  }
  const ids = ['first', 'second', 'third']
  expect(alignPlacements(placements, ids, 'y', 'start').second).toEqual({
    ...placements.second,
    y: 20,
  })
  expect(distributePlacements(placements, ids, 'x').second).toEqual({
    ...placements.second,
    x: 57.5,
  })
  expect(gridPlacements(images, placements, 12)).toEqual({
    first: { x: 0, y: 0, width: 15, height: 20 },
    second: { x: 27, y: 4, width: 30, height: 12 },
  })
})
