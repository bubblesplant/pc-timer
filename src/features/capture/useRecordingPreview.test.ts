import { beforeEach, expect, it, vi } from 'vite-plus/test'
import { effectScope, nextTick, shallowRef } from 'vue'
import { toolboxRequest } from '../toolbox/toolboxApi'
import { useRecordingPreview } from './useRecordingPreview'

vi.mock('../toolbox/toolboxApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../toolbox/toolboxApi')>()),
  toolboxRequest: vi.fn(),
}))

const request = vi.mocked(toolboxRequest)
const url = 'http://recording-preview.localhost/record-1'

function setup() {
  const clip = shallowRef({ id: 'record-1', state: 'ready' })
  const scope = effectScope()
  const model = scope.run(() => useRecordingPreview(() => clip.value.id))!
  return { clip, scope, ...model }
}

beforeEach(() => request.mockReset())

it('reuses the current media URL when saving the same clip', async () => {
  request.mockResolvedValueOnce({ url })
  const { clip, scope, preview } = setup()
  try {
    await nextTick()
    const loaded = preview.value
    clip.value = { ...clip.value, state: 'saved' }
    await nextTick()
    expect(preview.value).toBe(loaded)
    expect(loaded).toEqual({ state: 'ready', url })
    expect(request.mock.calls).toEqual([['record_preview', { recordingId: 'record-1' }]])
  } finally {
    scope.stop()
  }
})

it('exposes distinct request and playback failures and lets the user retry either', async () => {
  request.mockRejectedValueOnce({ message: '临时视频不可用。' }).mockResolvedValue({ url })
  const { scope, preview, retry, playbackFailed } = setup()
  try {
    await nextTick()
    expect(preview.value).toEqual({ state: 'error', message: '临时视频不可用。' })
    retry()
    await nextTick()
    expect(preview.value).toEqual({ state: 'ready', url })

    playbackFailed()
    expect(preview.value).toEqual({ state: 'error', message: '无法播放这段录屏。' })
    retry()
    await nextTick()
    expect(preview.value).toEqual({ state: 'ready', url })
    expect(request).toHaveBeenCalledTimes(3)
  } finally {
    scope.stop()
  }
})

it('ignores a delayed preview for another recording or a closed window', async () => {
  let resolveOld!: (response: { url: string }) => void
  let resolveClosed!: (response: { url: string }) => void
  request
    .mockReturnValueOnce(new Promise((resolve) => (resolveOld = resolve)))
    .mockResolvedValueOnce({ url: 'http://recording-preview.localhost/record-2' })
    .mockReturnValueOnce(new Promise((resolve) => (resolveClosed = resolve)))
  const { clip, scope, preview } = setup()
  try {
    clip.value = { ...clip.value, id: 'record-2' }
    await nextTick()
    resolveOld({ url })
    await nextTick()
    expect(preview.value).toEqual({
      state: 'ready',
      url: 'http://recording-preview.localhost/record-2',
    })

    clip.value = { ...clip.value, id: 'record-3' }
    await nextTick()
  } finally {
    scope.stop()
  }
  resolveClosed({ url: 'http://recording-preview.localhost/record-3' })
  await nextTick()
  expect(preview.value.state).toBe('loading')
})
