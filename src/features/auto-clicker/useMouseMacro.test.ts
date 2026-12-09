import type { MouseMacroSnapshot } from './useMouseMacro'
import { afterEach, beforeEach, expect, it, vi } from 'vite-plus/test'
import { onMounted, onUnmounted } from 'vue'
import { toolboxListen, toolboxRequest } from '../toolbox/toolboxApi'
import { useMouseMacro } from './useMouseMacro'

vi.mock('../toolbox/toolboxApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../toolbox/toolboxApi')>()),
  toolboxListen: vi.fn(),
  toolboxRequest: vi.fn(),
}))
vi.mock('vue', async (importOriginal) => ({
  ...(await importOriginal<typeof import('vue')>()),
  onMounted: vi.fn(),
  onUnmounted: vi.fn(),
}))

const request = vi.mocked(toolboxRequest)
const listen = vi.mocked(toolboxListen)

function deferred<Payload>() {
  let resolve!: (value: Payload) => void
  const promise = new Promise<Payload>((complete) => {
    resolve = complete
  })
  return { promise, resolve }
}

function snapshot(overrides: Partial<MouseMacroSnapshot> = {}): MouseMacroSnapshot {
  return {
    revision: 1,
    phase: 'idle',
    recording: null,
    playback: null,
    notice: null,
    error: null,
    ...overrides,
  }
}

function mount() {
  const controller = useMouseMacro(true)
  vi.mocked(onMounted).mock.lastCall![0]()
  return controller
}

function emit(payload: MouseMacroSnapshot) {
  const [event, handle] = listen.mock.lastCall!
  expect(event).toBe('mouse-macro-changed')
  handle(payload)
}

beforeEach(() => {
  vi.resetAllMocks()
  listen.mockResolvedValue(vi.fn())
})

afterEach(() => {
  for (const [unmount] of vi.mocked(onUnmounted).mock.calls) unmount()
})

it('subscribes before reading and retains a newer phase sent during the read', async () => {
  const listener = deferred<() => void>()
  const initial = deferred<MouseMacroSnapshot>()
  listen.mockReturnValueOnce(listener.promise)
  request.mockReturnValueOnce(initial.promise)
  const controller = mount()

  expect(request).not.toHaveBeenCalled()
  listener.resolve(vi.fn())
  await vi.waitFor(() => expect(request).toHaveBeenCalledOnce())
  emit(snapshot({ revision: 3, phase: 'recording' }))
  initial.resolve(snapshot())
  await vi.waitFor(() => expect(controller.connecting.value).toBe(false))

  expect(controller.phase.value).toBe('recording')
  expect(controller.canStop.value).toBe(true)
  expect(controller.canRecord.value).toBe(false)
})

it('can stop a countdown before the start response arrives', async () => {
  const arming = snapshot({ revision: 2, phase: 'armingRecord' })
  const start = deferred<MouseMacroSnapshot>()
  request
    .mockResolvedValueOnce(snapshot())
    .mockReturnValueOnce(start.promise)
    .mockResolvedValueOnce(snapshot({ revision: 3, notice: '已取消录制。' }))
  const controller = mount()
  await vi.waitFor(() => expect(controller.ready.value).toBe(true))

  const started = controller.record()
  emit(arming)
  expect(controller.secondsRemaining.value).toBe(3)
  await controller.stop()
  start.resolve(arming)
  await started

  expect(request).toHaveBeenLastCalledWith('mouse_macro_stop', undefined)
  expect(controller.active.value).toBe(false)
  expect(controller.secondsRemaining.value).toBe(0)
  expect(controller.notice.value).toBe('已取消录制。')
})

it('rejects invalid repeat counts and plays a completed recording with the validated count', async () => {
  const recording = { eventCount: 48, durationMs: 1_200 }
  request.mockResolvedValueOnce(snapshot({ recording })).mockResolvedValueOnce(
    snapshot({
      revision: 2,
      phase: 'armingPlay',
      recording,
      playback: { iteration: 0, repeats: 100 },
    }),
  )
  const controller = mount()
  await vi.waitFor(() => expect(controller.ready.value).toBe(true))

  expect(controller.repeats.value).toBe(1)
  for (const value of ['', '0', '101', '1.5', '1e2']) {
    controller.repeatInput.value = value
    expect(controller.canPlay.value).toBe(false)
    await controller.play()
  }
  expect(request).toHaveBeenCalledOnce()

  controller.repeatInput.value = '100'
  await controller.play()
  expect(request).toHaveBeenLastCalledWith('mouse_macro_play', { repeats: 100 })
  expect(controller.phase.value).toBe('armingPlay')
  expect(controller.recording.value).toEqual(recording)
})
