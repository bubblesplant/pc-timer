import { expect, it } from 'vite-plus/test'
import { textAnnotationOrigin } from './annotationGeometry'

it('keeps the text at the click position when there is space for the first line', () => {
  const position = { x: 120, y: 72 }
  expect(textAnnotationOrigin(position, { width: 300, height: 200 }, 24)).toEqual(position)
})

it('insets a new text origin near an edge and keeps it inside a tiny crop', () => {
  expect(textAnnotationOrigin({ x: 296, y: 193 }, { width: 300, height: 200 }, 24)).toEqual({
    x: 276,
    y: 152,
  })
  expect(textAnnotationOrigin({ x: 2, y: 3 }, { width: 5, height: 6 }, 24)).toEqual({
    x: 0,
    y: 0,
  })
})
