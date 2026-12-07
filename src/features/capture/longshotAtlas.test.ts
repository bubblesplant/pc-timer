import { afterEach, expect, it, vi } from 'vite-plus/test'
import { appendLongshotStrip } from './longshotAtlas'

function stubCanvases() {
  const contexts: { drawImage: ReturnType<typeof vi.fn> }[] = []
  const create = vi.fn(() => {
    const context = { drawImage: vi.fn() }
    contexts.push(context)
    return { style: {}, getContext: () => context }
  })
  vi.stubGlobal('document', { createElement: create })
  return { create, contexts }
}

afterEach(() => vi.unstubAllGlobals())

it('paints only the vertical delta when the previous canvas has room', () => {
  const { create, contexts } = stubCanvases()
  const first = {} as HTMLImageElement
  const strip = {} as HTMLImageElement
  const initial = appendLongshotStrip(
    undefined,
    first,
    { widthPx: 1_020, heightPx: 400 },
    'vertical',
  )
  const next = appendLongshotStrip(initial, strip, { widthPx: 1_020, heightPx: 430 }, 'vertical')

  expect(create).toHaveBeenCalledOnce()
  expect(next.canvas).toBe(initial.canvas)
  expect(next.canvas.width).toBe(512)
  expect(next.canvas.height).toBe(256)
  expect(contexts[0].drawImage.mock.calls).toEqual([
    [first, 0, 0, 512, 201],
    [strip, 0, 200, 512, 16],
  ])
})

it('grows a horizontal canvas by capacity and copies prior pixels only when reallocating', () => {
  const { create, contexts } = stubCanvases()
  const strip = {} as HTMLImageElement
  const initial = appendLongshotStrip(
    undefined,
    strip,
    { widthPx: 250, heightPx: 500 },
    'horizontal',
  )
  const next = appendLongshotStrip(initial, strip, { widthPx: 300, heightPx: 500 }, 'horizontal')
  const later = appendLongshotStrip(next, strip, { widthPx: 420, heightPx: 500 }, 'horizontal')

  expect(create).toHaveBeenCalledTimes(2)
  expect(next.canvas).not.toBe(initial.canvas)
  expect(later.canvas).toBe(next.canvas)
  expect(next.canvas.width).toBe(512)
  expect(next.canvas.height).toBe(500)
  expect(contexts[1].drawImage.mock.calls).toEqual([
    [initial.canvas, 0, 0, 250, 500, 0, 0, 250, 500],
    [strip, 250, 0, 50, 500],
    [strip, 300, 0, 120, 500],
  ])
})

it('reduces scale once at the atlas limit and never allocates beyond the preview budget', () => {
  const { contexts } = stubCanvases()
  const strip = {} as HTMLImageElement
  const initial = appendLongshotStrip(
    undefined,
    strip,
    { widthPx: 512, heightPx: 3_900 },
    'vertical',
  )
  const larger = appendLongshotStrip(initial, strip, { widthPx: 512, heightPx: 4_100 }, 'vertical')
  expect(initial.canvas.height).toBe(4_096)
  expect(larger.scale).toBe(0.5)
  expect(larger.canvas.width).toBe(256)
  expect(larger.canvas.height).toBe(4_096)
  expect(contexts[1].drawImage.mock.calls).toEqual([
    [initial.canvas, 0, 0, 512, 3_900, 0, 0, 256, 1_950],
    [strip, 0, 1_950, 256, 100],
  ])
})
