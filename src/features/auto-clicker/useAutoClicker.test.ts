import type { AutoClickerState } from './autoClickerSettings'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { beforeEach, expect, it, vi } from 'vite-plus/test'
import { onMounted, onUnmounted } from 'vue'
import { defaultSettings, parseInterval } from './autoClickerSettings'
import { useAutoClicker } from './useAutoClicker'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }))
vi.mock('vue', async (importOriginal) => ({
  ...(await importOriginal<typeof import('vue')>()),
  onMounted: vi.fn(),
  onUnmounted: vi.fn(),
}))

const invokeCommand = vi.mocked(invoke)
const listenEvent = vi.mocked(listen)
const stateEvent = 'auto-clicker-state-changed'

function deferred<Payload>() {
  let resolve!: (value: Payload) => void
  const promise = new Promise<Payload>((complete) => {
    resolve = complete
  })
  return { promise, resolve }
}

function snapshot(overrides: Partial<AutoClickerState> = {}): AutoClickerState {
  return {
    revision: 1,
    settings: defaultSettings,
    running: false,
    shortcutRegistered: true,
    error: null,
    ...overrides,
  }
}

function emitState(payload: AutoClickerState) {
  const [event, listener, options] = listenEvent.mock.lastCall!
  expect(event).toBe(stateEvent)
  expect(options).toEqual({ target: 'main' })
  listener({ event, id: 1, payload })
}

function mountClicker(desktop = true) {
  const clicker = useAutoClicker(desktop)
  const [mount] = vi.mocked(onMounted).mock.lastCall!
  const [unmount] = vi.mocked(onUnmounted).mock.lastCall!
  mount()
  return { clicker, unmount }
}

async function mountReady(initial = snapshot()) {
  invokeCommand.mockResolvedValueOnce(initial)
  const mounted = mountClicker()
  await vi.waitFor(() => expect(mounted.clicker.ready.value).toBe(true))
  return mounted
}

beforeEach(() => {
  vi.resetAllMocks()
  listenEvent.mockResolvedValue(vi.fn())
})

it('subscribes before requesting the snapshot and ignores a late, older response', async () => {
  const registration = deferred<() => void>()
  const initial = deferred<AutoClickerState>()
  listenEvent.mockReturnValueOnce(registration.promise)
  invokeCommand.mockReturnValueOnce(initial.promise)
  const { clicker } = mountClicker()

  expect(invokeCommand).not.toHaveBeenCalled()
  registration.resolve(vi.fn())
  await vi.waitFor(() => expect(invokeCommand).toHaveBeenCalledOnce())
  emitState(snapshot({ revision: 3, running: true }))
  initial.resolve(snapshot())
  await vi.waitFor(() => expect(clicker.connecting.value).toBe(false))
  emitState(snapshot({ revision: 2, error: '过期错误' }))

  expect(invokeCommand).toHaveBeenCalledExactlyOnceWith('get_auto_clicker_state')
  expect(clicker.running.value).toBe(true)
  expect(clicker.canEdit.value).toBe(false)
  expect(clicker.error.value).toBe('')
})

it('keeps a draft through background shortcut changes and stops from the panel', async () => {
  const { clicker } = await mountReady()
  clicker.draft.value.interval = '1200'
  const settings = { ...defaultSettings, shortcut: 'Ctrl+F8' }
  emitState(snapshot({ revision: 2, settings, running: true }))

  expect(clicker.canSave.value).toBe(false)
  expect(clicker.canStart.value).toBe(false)
  expect(clicker.canStop.value).toBe(true)
  expect(clicker.draft.value.interval).toBe('1200')

  invokeCommand.mockResolvedValueOnce(snapshot({ revision: 3, settings }))
  await clicker.stop()

  expect(invokeCommand).toHaveBeenLastCalledWith('set_auto_clicker_running', { running: false })
  expect(clicker.running.value).toBe(false)
  expect(clicker.canSave.value).toBe(true)
  expect(clicker.draft.value.interval).toBe('1200')
  invokeCommand.mockResolvedValueOnce(
    snapshot({ revision: 4, settings: { ...settings, intervalMs: 1200 } }),
  )
  await clicker.save()

  expect(invokeCommand).toHaveBeenLastCalledWith('configure_auto_clicker', {
    settings: { ...settings, intervalMs: 1200 },
  })
  expect(clicker.canStart.value).toBe(true)
})

it.each(['F8', 'Ctrl+F8', 'Alt+2', 'Shift+A'])(
  'accepts the native binding %s',
  async (shortcut) => {
    const { clicker } = await mountReady(snapshot({ settings: { ...defaultSettings, shortcut } }))

    expect(clicker.dirty.value).toBe(false)
    expect(clicker.canStart.value).toBe(true)
  },
)

it('requires explicitly saving valid settings before the panel can start', async () => {
  const { clicker } = await mountReady()
  clicker.draft.value = { button: 'right', interval: '125', modifiers: 'Ctrl+Shift', key: 'A' }
  const settings = { button: 'right', intervalMs: 125, shortcut: 'Ctrl+Shift+A' } as const
  const configuration = deferred<AutoClickerState>()
  invokeCommand
    .mockReturnValueOnce(configuration.promise)
    .mockResolvedValueOnce(snapshot({ revision: 3, settings, running: true }))

  await clicker.start()
  expect(invokeCommand).toHaveBeenCalledExactlyOnceWith('get_auto_clicker_state')
  const save = clicker.save()
  expect(invokeCommand.mock.calls).toEqual([
    ['get_auto_clicker_state'],
    ['configure_auto_clicker', { settings }],
  ])
  expect(clicker.canEdit.value).toBe(false)
  configuration.resolve(snapshot({ revision: 2, settings }))
  await save

  expect(invokeCommand).toHaveBeenCalledTimes(2)
  expect(clicker.running.value).toBe(false)
  expect(clicker.canStart.value).toBe(true)
  await clicker.start()

  expect(invokeCommand).toHaveBeenLastCalledWith('set_auto_clicker_running', { running: true })
  expect(clicker.running.value).toBe(true)
  expect(clicker.settings.value).toEqual(settings)
})

it('shows a shortcut conflict without starting, then saves a corrected shortcut without starting', async () => {
  const { clicker } = await mountReady()
  clicker.draft.value.key = 'F9'
  invokeCommand.mockRejectedValueOnce('快捷键已被占用。')
  await clicker.save()
  emitState(snapshot({ revision: 2 }))

  expect(clicker.error.value).toBe('快捷键已被占用。')
  expect(clicker.draft.value.key).toBe('F9')
  expect(clicker.running.value).toBe(false)
  expect(clicker.settings.value.shortcut).toBe(defaultSettings.shortcut)
  expect(invokeCommand).toHaveBeenCalledTimes(2)

  clicker.draft.value.key = 'F10'
  const settings = { ...defaultSettings, shortcut: 'Ctrl+Alt+F10' }
  invokeCommand.mockResolvedValueOnce(snapshot({ revision: 3, settings }))
  await clicker.save()

  expect(invokeCommand).toHaveBeenLastCalledWith('configure_auto_clicker', { settings })
  expect(invokeCommand).toHaveBeenCalledTimes(3)
  expect(clicker.error.value).toBe('')
  expect(clicker.running.value).toBe(false)
  expect(clicker.canSave.value).toBe(false)
})

it('does not start if the native shortcut remains unbound', async () => {
  const unbound = snapshot({ shortcutRegistered: false, error: '无法注册快捷键。' })
  const { clicker } = await mountReady(unbound)
  expect(clicker.error.value).toBe('无法注册快捷键。')
  expect(clicker.canSave.value).toBe(true)
  invokeCommand.mockResolvedValueOnce({ ...unbound, revision: 2 })

  await clicker.start()
  expect(invokeCommand).toHaveBeenCalledTimes(1)
  await clicker.save()

  expect(invokeCommand).toHaveBeenLastCalledWith('configure_auto_clicker', {
    settings: defaultSettings,
  })
  expect(invokeCommand).toHaveBeenCalledTimes(2)
  expect(clicker.running.value).toBe(false)
})

it('can resave the defaults after a persisted-settings read error', async () => {
  const { clicker } = await mountReady(snapshot({ error: '无法读取已保存的连点器设置。' }))
  expect(clicker.canSave.value).toBe(true)
  invokeCommand.mockResolvedValueOnce(snapshot({ revision: 2 }))

  await clicker.save()

  expect(invokeCommand).toHaveBeenLastCalledWith('configure_auto_clicker', {
    settings: defaultSettings,
  })
  expect(clicker.error.value).toBe('')
  expect(clicker.canSave.value).toBe(false)
})

it('lets the panel stop while a start reply is pending without resurrecting stale running state', async () => {
  const { clicker } = await mountReady()
  const started = deferred<AutoClickerState>()
  invokeCommand
    .mockReturnValueOnce(started.promise)
    .mockResolvedValueOnce(snapshot({ revision: 3 }))

  const start = clicker.start()
  emitState(snapshot({ revision: 2, running: true }))
  expect(clicker.canStop.value).toBe(true)
  await clicker.stop()
  started.resolve(snapshot({ revision: 2, running: true }))
  await start

  expect(invokeCommand.mock.calls.slice(1)).toEqual([
    ['set_auto_clicker_running', { running: true }],
    ['set_auto_clicker_running', { running: false }],
  ])
  expect(clicker.running.value).toBe(false)
})

it('retries a failed read without registering the same event twice', async () => {
  invokeCommand.mockRejectedValueOnce('暂时无法读取连点状态。').mockResolvedValueOnce(snapshot())
  const { clicker } = mountClicker()
  await vi.waitFor(() => expect(clicker.error.value).toBe('暂时无法读取连点状态。'))

  await clicker.connect()

  expect(clicker.ready.value).toBe(true)
  expect(clicker.error.value).toBe('')
  expect(listenEvent).toHaveBeenCalledOnce()
  expect(invokeCommand).toHaveBeenCalledTimes(2)
})

it('detaches an event listener registered after the panel is unmounted', async () => {
  const registration = deferred<() => void>()
  listenEvent.mockReturnValueOnce(registration.promise)
  const { clicker, unmount } = mountClicker()
  unmount()
  const detach = vi.fn()
  registration.resolve(detach)

  await vi.waitFor(() => expect(detach).toHaveBeenCalledOnce())
  emitState(snapshot({ revision: 2, running: true }))
  expect(invokeCommand).not.toHaveBeenCalled()
  expect(clicker.ready.value).toBe(false)
})

it('ignores a pending save response after unmount', async () => {
  const detach = vi.fn()
  listenEvent.mockResolvedValueOnce(detach)
  const { clicker, unmount } = await mountReady()
  clicker.draft.value.interval = '125'
  const configuration = deferred<AutoClickerState>()
  invokeCommand.mockReturnValueOnce(configuration.promise)

  const save = clicker.save()
  unmount()
  configuration.resolve(
    snapshot({ revision: 2, settings: { ...defaultSettings, intervalMs: 125 } }),
  )
  await save

  expect(detach).toHaveBeenCalledOnce()
  expect(invokeCommand).toHaveBeenCalledTimes(2)
  expect(clicker.settings.value).toEqual(defaultSettings)
})

it('rejects invalid intervals and treats the desktop limits as inclusive', async () => {
  const { clicker } = await mountReady()
  clicker.draft.value.interval = '49'
  expect(clicker.canStart.value).toBe(false)
  await clicker.save()
  await clicker.start()

  expect(invokeCommand).toHaveBeenCalledOnce()
  expect(['50', '60000'].map(parseInterval)).toEqual([50, 60_000])
  expect(['', '49', '60001', '1e2', '50.5'].map(parseInterval)).toEqual([
    null,
    null,
    null,
    null,
    null,
  ])
})

it('does not connect to native actions in the web preview', async () => {
  const { clicker } = mountClicker(false)
  await clicker.connect()
  await clicker.start()
  await clicker.save()
  await clicker.stop()

  expect(listenEvent).not.toHaveBeenCalled()
  expect(invokeCommand).not.toHaveBeenCalled()
  expect(clicker.settings.value).toEqual(defaultSettings)
})
