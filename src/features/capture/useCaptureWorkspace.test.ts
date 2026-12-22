import type { CaptureSnapshot, ImageRef } from '../toolbox/toolboxApi'
import { beforeEach, expect, it, vi } from 'vite-plus/test'
import { nextTick, onMounted } from 'vue'
import { toolboxListen, toolboxRequest } from '../toolbox/toolboxApi'
import { useCaptureWorkspace } from './useCaptureWorkspace'

vi.mock('vue', async (importOriginal) => ({
  ...(await importOriginal<typeof import('vue')>()),
  onMounted: vi.fn(),
  onUnmounted: vi.fn(),
}))

vi.mock('../toolbox/toolboxApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../toolbox/toolboxApi')>()),
  toolboxListen: vi.fn(),
  toolboxRequest: vi.fn(),
}))

const listen = vi.mocked(toolboxListen)
const request = vi.mocked(toolboxRequest)

function snapshot(overrides: Partial<CaptureSnapshot> = {}): CaptureSnapshot {
  return {
    sessionId: 'session-1',
    revision: 1,
    state: 'selecting',
    purpose: 'screenshot',
    topologyEpoch: 1,
    monitors: [],
    snapWindows: [],
    selection: null,
    editorMonitorId: null,
    editorBoundsPx: null,
    image: null,
    error: null,
    ...overrides,
  }
}

function image(assetId: string, revision = 1): ImageRef {
  return { assetId, revision, widthPx: 800, heightPx: 500 }
}

function emit(next: CaptureSnapshot) {
  const [event, listener] = listen.mock.lastCall!
  expect(event).toBe('toolbox-capture-changed')
  listener(next)
}

async function mountReady() {
  const capture = useCaptureWorkspace(true)
  const [mount] = vi.mocked(onMounted).mock.lastCall!
  mount()
  await vi.waitFor(() => expect(capture.ready.value).toBe(true))
  return capture
}

beforeEach(() => {
  vi.resetAllMocks()
  listen.mockResolvedValue(vi.fn())
  request.mockResolvedValue({ captureModes: ['region'] })
})

it('does not revive a completed session when the request or events arrive out of order', async () => {
  const capture = await mountReady()
  let resolveBegin!: (value: CaptureSnapshot) => void
  request.mockReturnValueOnce(
    new Promise((resolve) => {
      resolveBegin = resolve
    }),
  )
  const beginning = capture.begin()
  emit(snapshot({ revision: 3, state: 'editing', image: image('original') }))
  emit(snapshot({ revision: 2, state: 'cancelled' }))
  const edited = image('original', 2)
  emit(snapshot({ revision: 4, state: 'finished', image: edited }))
  resolveBegin(snapshot({ state: 'preparing' }))
  await beginning
  emit(snapshot({ revision: 5, state: 'selecting' }))

  expect(capture.busy.value).toBe(false)
  expect(capture.selected.value).toBe('session-1')
  expect(capture.entries.value).toEqual([{ sessionId: 'session-1', image: edited }])
})

it('opens a recording selection without starting a recording', async () => {
  const capture = await mountReady()
  request.mockResolvedValueOnce(snapshot({ state: 'preparing', purpose: 'recording' }))

  await capture.begin('recording')

  expect(request.mock.calls.slice(1)).toEqual([
    [
      'capture_begin',
      { target: { kind: 'region' }, delayMs: 0, includeCursor: false, purpose: 'recording' },
    ],
  ])
  expect(capture.busy.value).toBe(true)
  expect(capture.entries.value).toEqual([])
})

it('releases evicted assets only after no filmstrip or editor still uses the asset ID', async () => {
  const capture = await mountReady()
  const shared = image('shared')
  const nextEvicted = image('second')
  const completed = [shared, nextEvicted, image('third'), image('fourth'), image('fifth')]
  for (const [index, reference] of completed.entries()) {
    emit(snapshot({ sessionId: `session-${index + 1}`, state: 'finished', image: reference }))
  }
  capture.selected.value = 'session-1'
  emit(snapshot({ sessionId: 'session-6', state: 'finished', image: image('shared', 2) }))
  await nextTick()
  expect(capture.image.value).toEqual(image('shared', 2))
  expect(request.mock.calls.filter(([command]) => command === 'image_release')).toEqual([])

  emit(snapshot({ sessionId: 'session-7', state: 'finished', image: image('seventh') }))
  await nextTick()
  expect(capture.entries.value).toHaveLength(5)
  expect(request.mock.calls.filter(([command]) => command === 'image_release')).toEqual([
    ['image_release', { image: nextEvicted }],
  ])
})

it('opens a composed image for editing and keeps the current screenshot filmstrip', async () => {
  const capture = await mountReady()
  const screenshot = image('screenshot')
  emit(snapshot({ state: 'finished', image: screenshot }))
  const composed = image('composed')

  capture.openCollageImage(composed)
  capture.openCollageImage(composed)

  expect(capture.image.value).toEqual(composed)
  expect(capture.entries.value.map((entry) => entry.image)).toEqual([composed, screenshot])
  await nextTick()
  expect(request.mock.calls.filter(([command]) => command === 'image_release')).toEqual([])
})
