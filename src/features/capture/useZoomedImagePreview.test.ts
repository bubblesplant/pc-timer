import { afterEach, beforeEach, expect, it, vi } from 'vite-plus/test'
import { effectScope, nextTick, shallowRef } from 'vue'
import { readImageUrl } from '../toolbox/toolboxApi'
import { useZoomedImagePreview } from './useZoomedImagePreview'

vi.mock('../toolbox/toolboxApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../toolbox/toolboxApi')>()),
  readImageUrl: vi.fn(),
}))

const read = vi.mocked(readImageUrl)
const decode = vi.fn<() => Promise<void>>()
const image = { assetId: 'asset-long', revision: 1, widthPx: 831, heightPx: 6072 }

function setup(needed = false, naturalWidth = 263, naturalHeight = 1920) {
  const element = { naturalWidth, naturalHeight } as HTMLImageElement
  const preview = shallowRef({ image, element })
  const needsDetail = shallowRef(needed)
  const scope = effectScope()
  const detail = scope.run(() =>
    useZoomedImagePreview(
      () => preview.value,
      () => needsDetail.value,
    ),
  )!
  return { preview, needsDetail, scope, detail }
}

async function flushPreview() {
  for (let turn = 0; turn < 5; turn++) await nextTick()
}

beforeEach(() => {
  read.mockReset()
  decode.mockReset().mockResolvedValue(undefined)
  vi.stubGlobal(
    'Image',
    class {
      src = ''
      decode = decode
    },
  )
  vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined)
})

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

it('uses the ordinary preview until detail is needed and fetches the long image only once', async () => {
  let resolveImage!: (url: string) => void
  read.mockReturnValueOnce(new Promise((resolve) => (resolveImage = resolve)))
  const state = setup()
  try {
    await flushPreview()
    expect(read).not.toHaveBeenCalled()
    state.needsDetail.value = true
    await flushPreview()
    expect(read).toHaveBeenCalledWith(image, 'full')
    expect(state.detail.value).toBeNull()
    state.needsDetail.value = false
    await flushPreview()
    state.needsDetail.value = true
    await flushPreview()
    resolveImage('blob:long')
    await flushPreview()
    const loaded = state.detail.value
    expect(loaded?.src).toBe('blob:long')
    state.needsDetail.value = false
    await flushPreview()
    expect(state.detail.value).toBeNull()
    expect(URL.revokeObjectURL).not.toHaveBeenCalled()
    state.needsDetail.value = true
    await flushPreview()
    expect(state.detail.value).toBe(loaded)
    expect(read).toHaveBeenCalledOnce()
  } finally {
    state.scope.stop()
  }
  expect(vi.mocked(URL.revokeObjectURL).mock.calls).toEqual([['blob:long']])
})

it('does not request an original when the preview already has its full resolution', async () => {
  const state = setup(true, image.widthPx, image.heightPx)
  try {
    await flushPreview()
    expect(read).not.toHaveBeenCalled()
    expect(state.detail.value).toBeNull()
  } finally {
    state.scope.stop()
  }
})

it('releases an older revision that arrives after the current revision', async () => {
  let resolveOld!: (url: string) => void
  read
    .mockReturnValueOnce(new Promise((resolve) => (resolveOld = resolve)))
    .mockResolvedValueOnce('blob:latest')
  const state = setup(true)
  try {
    state.preview.value = { ...state.preview.value, image: { ...image, revision: 2 } }
    await flushPreview()
    resolveOld('blob:old')
    await flushPreview()
    expect(state.detail.value?.src).toBe('blob:latest')
    expect(decode).toHaveBeenCalledOnce()
    expect(vi.mocked(URL.revokeObjectURL).mock.calls).toEqual([['blob:old']])
    state.needsDetail.value = false
    state.preview.value = { ...state.preview.value, image: { ...image, revision: 3 } }
    await flushPreview()
    expect(state.detail.value).toBeNull()
    expect(URL.revokeObjectURL).toHaveBeenCalledWith('blob:latest')
  } finally {
    state.scope.stop()
  }
})

it('discards an image whose decoding finishes after disposal', async () => {
  let finishDecode!: () => void
  read.mockResolvedValueOnce('blob:decoding')
  decode.mockReturnValueOnce(new Promise((resolve) => (finishDecode = resolve)))
  const state = setup(true)
  try {
    await flushPreview()
    expect(decode).toHaveBeenCalledOnce()
    state.scope.stop()
    finishDecode()
    await flushPreview()
    expect(state.detail.value).toBeNull()
    expect(vi.mocked(URL.revokeObjectURL).mock.calls).toEqual([['blob:decoding']])
  } finally {
    state.scope.stop()
  }
})

it('keeps the ordinary preview after a read or decode failure without retrying the same revision', async () => {
  read.mockRejectedValueOnce(new Error('read failed')).mockResolvedValueOnce('blob:invalid')
  decode.mockRejectedValueOnce(new Error('invalid PNG'))
  const state = setup(true)
  try {
    await flushPreview()
    expect(state.detail.value).toBeNull()
    expect(URL.revokeObjectURL).not.toHaveBeenCalled()
    state.preview.value = { ...state.preview.value, image: { ...image, revision: 2 } }
    await flushPreview()
    expect(state.detail.value).toBeNull()
    state.needsDetail.value = false
    await flushPreview()
    state.needsDetail.value = true
    await flushPreview()
    expect(read).toHaveBeenCalledTimes(2)
    expect(vi.mocked(URL.revokeObjectURL).mock.calls).toEqual([['blob:invalid']])
  } finally {
    state.scope.stop()
  }
})
