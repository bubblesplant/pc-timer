import type { LongshotSnapshot } from './captureMedia'
import { afterEach, beforeEach, expect, it, vi } from 'vite-plus/test'
import { effectScope, nextTick, shallowRef } from 'vue'
import { readLongshotUrl } from '../toolbox/toolboxApi'
import { useLongshotPreview } from './useLongshotPreview'
import { decodePngPreview } from './usePngPreview'

vi.mock('../toolbox/toolboxApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../toolbox/toolboxApi')>()),
  readLongshotUrl: vi.fn(),
}))

vi.mock('./usePngPreview', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./usePngPreview')>()),
  decodePngPreview: vi.fn(),
}))

const read = vi.mocked(readLongshotUrl)
const decode = vi.mocked(decodePngPreview)

function shot(changes: Partial<LongshotSnapshot> = {}): LongshotSnapshot {
  return {
    longshotId: 'shot-1',
    revision: 1,
    sections: 1,
    widthPx: 600,
    heightPx: 420,
    viewportOffsetPx: 0,
    match: 'initial',
    ...changes,
  }
}

function setup(initial: LongshotSnapshot = shot()) {
  const snapshot = shallowRef<LongshotSnapshot | null>(initial)
  const enabled = shallowRef(true)
  const scope = effectScope()
  const state = scope.run(() =>
    useLongshotPreview(
      () => snapshot.value,
      () => enabled.value,
      () => 'vertical',
    ),
  )!
  return { snapshot, enabled, scope, ...state }
}

async function flushPreview() {
  for (let turn = 0; turn < 5; turn++) await nextTick()
}

beforeEach(() => {
  read.mockReset()
  decode.mockReset()
  decode.mockImplementation(async (src) => ({ src }) as HTMLImageElement)
  vi.stubGlobal('document', {
    createElement: () => ({ style: {}, getContext: () => ({ drawImage: vi.fn() }) }),
  })
  vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined)
})

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
  vi.useRealTimers()
})

it('loads the first section once and does not reread the PNG on a move or missed match', async () => {
  read.mockResolvedValue('blob:first')
  const live = setup()
  try {
    await flushPreview()
    const first = live.preview.value
    expect(first?.sections).toBe(1)
    expect(read.mock.calls).toEqual([['shot-1', 0, 1, 512]])
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:first')
    live.snapshot.value = shot({ revision: 2, match: 'unmatched', viewportOffsetPx: null })
    await flushPreview()
    live.snapshot.value = shot({ revision: 3, match: 'unchanged', viewportOffsetPx: 0 })
    await flushPreview()
    expect(live.preview.value).toBe(first)
    expect(read).toHaveBeenCalledOnce()
  } finally {
    live.scope.stop()
  }
})

it('appends completed strips and coalesces newer sections into the next request', async () => {
  let resolveIntermediate!: (url: string) => void
  let resolveLatest!: (url: string) => void
  read
    .mockResolvedValueOnce('blob:first')
    .mockReturnValueOnce(new Promise((resolve) => (resolveIntermediate = resolve)))
    .mockReturnValueOnce(new Promise((resolve) => (resolveLatest = resolve)))
  const live = setup()
  try {
    await flushPreview()
    const first = live.preview.value
    live.snapshot.value = shot({ revision: 2, sections: 2, heightPx: 600 })
    await flushPreview()
    live.snapshot.value = shot({ revision: 4, sections: 4, heightPx: 950 })
    await flushPreview()
    expect(read.mock.calls).toEqual([
      ['shot-1', 0, 1, 512],
      ['shot-1', 1, 2, 512],
    ])
    expect(live.preview.value).toBe(first)
    resolveIntermediate('blob:intermediate')
    await flushPreview()
    expect(read).toHaveBeenLastCalledWith('shot-1', 2, 4, 512)
    expect(live.preview.value).toMatchObject({
      sections: 2,
      heightPx: 600,
    })
    expect(live.preview.value?.atlas.canvas).toBe(first?.atlas.canvas)
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:intermediate')
    resolveLatest('blob:latest')
    await flushPreview()
    expect(live.preview.value).toMatchObject({ sections: 4, heightPx: 950 })
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:latest')
  } finally {
    live.scope.stop()
  }
})

it('does not show a preview from a previous capture that completes after switching sessions', async () => {
  let resolvePrevious!: (url: string) => void
  read
    .mockReturnValueOnce(new Promise((resolve) => (resolvePrevious = resolve)))
    .mockResolvedValueOnce('blob:current')
  const live = setup()
  try {
    live.snapshot.value = shot({ longshotId: 'shot-2' })
    await flushPreview()
    resolvePrevious('blob:previous')
    await flushPreview()
    expect(decode.mock.calls).toEqual([['blob:current']])
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:previous')
    expect(live.preview.value).toMatchObject({ longshotId: 'shot-2', sections: 1 })
    expect(read.mock.calls).toEqual([
      ['shot-1', 0, 1, 512],
      ['shot-2', 0, 1, 512],
    ])
  } finally {
    live.scope.stop()
  }
})

it('bounds busy retries and keeps older good content if the requested thumbnail fails', async () => {
  vi.useFakeTimers()
  const busy = { code: 'BUSY', retryable: true, message: '预览暂时繁忙。' }
  read.mockResolvedValueOnce('blob:first').mockRejectedValue(busy)
  const live = setup()
  try {
    await flushPreview()
    const first = live.preview.value
    live.snapshot.value = shot({ revision: 2, sections: 2, heightPx: 600 })
    await vi.advanceTimersByTimeAsync(2_000)
    expect(read.mock.calls.filter(([, , sections]) => sections === 2)).toHaveLength(3)
    expect(live.preview.value).toBe(first)
    expect(live.error.value).toBe('预览暂时繁忙。')
    read.mockResolvedValueOnce('blob:retry')
    live.retry()
    await flushPreview()
    expect(live.preview.value?.sections).toBe(2)
    expect(decode).toHaveBeenLastCalledWith('blob:retry')
    expect(live.error.value).toBe('')
  } finally {
    live.scope.stop()
  }
})

it('replaces a busy retry immediately when a newer thumbnail is available', async () => {
  vi.useFakeTimers()
  read
    .mockResolvedValueOnce('blob:first')
    .mockRejectedValueOnce({ code: 'BUSY', retryable: true })
    .mockResolvedValueOnce('blob:latest')
  const live = setup()
  try {
    await flushPreview()
    live.snapshot.value = shot({ revision: 2, sections: 2 })
    await vi.advanceTimersByTimeAsync(20)
    expect(read).toHaveBeenLastCalledWith('shot-1', 1, 2, 512)
    expect(live.preview.value?.sections).toBe(1)

    live.snapshot.value = shot({ revision: 3, sections: 3, heightPx: 670 })
    await vi.advanceTimersByTimeAsync(0)
    expect(read).toHaveBeenLastCalledWith('shot-1', 1, 3, 512)
    expect(live.preview.value?.sections).toBe(3)
    expect(decode).toHaveBeenLastCalledWith('blob:latest')

    await vi.advanceTimersByTimeAsync(250)
    expect(read).toHaveBeenCalledTimes(3)
  } finally {
    live.scope.stop()
  }
})

it('does not fetch while finishing and revokes a late URL after the control is disposed', async () => {
  let resolvePreview!: (url: string) => void
  read
    .mockResolvedValueOnce('blob:first')
    .mockReturnValueOnce(new Promise((resolve) => (resolvePreview = resolve)))
  const live = setup()
  try {
    await flushPreview()
    live.enabled.value = false
    live.snapshot.value = shot({ revision: 2, sections: 2 })
    await flushPreview()
    expect(read).toHaveBeenCalledOnce()
    expect(live.preview.value?.sections).toBe(1)
    live.enabled.value = true
    await flushPreview()
    expect(read).toHaveBeenCalledTimes(2)
    live.scope.stop()
    resolvePreview('blob:late')
    await flushPreview()
    expect(live.preview.value).toBeNull()
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:late')
  } finally {
    live.scope.stop()
  }
})

it('does not append a strip decoded while paused and requests the same range on resume', async () => {
  let resolveDecode!: (image: HTMLImageElement) => void
  read.mockResolvedValueOnce('blob:first').mockResolvedValue('blob:second')
  const live = setup()
  try {
    await flushPreview()
    decode.mockReturnValueOnce(new Promise((resolve) => (resolveDecode = resolve)))
    live.snapshot.value = shot({ revision: 2, sections: 2, heightPx: 630 })
    await flushPreview()
    live.enabled.value = false
    resolveDecode({ src: 'blob:second' } as HTMLImageElement)
    await flushPreview()
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:second')
    expect(live.preview.value?.sections).toBe(1)

    live.enabled.value = true
    await flushPreview()
    expect(read.mock.calls.slice(1)).toEqual([
      ['shot-1', 1, 2, 512],
      ['shot-1', 1, 2, 512],
    ])
    expect(live.preview.value?.sections).toBe(2)
  } finally {
    live.scope.stop()
  }
})
