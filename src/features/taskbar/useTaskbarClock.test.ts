import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { beforeEach, expect, it, vi } from 'vite-plus/test'
import { onMounted } from 'vue'
import { readPreference, writePreference } from '../../lib/preferences'
import { useTaskbarClock } from './useTaskbarClock'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn() }))
vi.mock('../../lib/preferences', () => ({ readPreference: vi.fn(), writePreference: vi.fn() }))
vi.mock('vue', async (importOriginal) => ({
  ...(await importOriginal<typeof import('vue')>()),
  onMounted: vi.fn(),
  onUnmounted: vi.fn(),
}))

const invokeCommand = vi.mocked(invoke)
const listenEvent = vi.mocked(listen)
const readStoredPreference = vi.mocked(readPreference)
const writeStoredPreference = vi.mocked(writePreference)
const settingsEvent = 'taskbar-settings-requested'
const compactResponse = { appearance: { dark: false, accent: '#6351ac' }, coverIssue: null }
const expandedResponse = { appearance: null, coverIssue: null }

function deferred<Value>() {
  let resolve!: (value: Value) => void
  const promise = new Promise<Value>((complete) => {
    resolve = complete
  })
  return { promise, resolve }
}

function mountTaskbarClock() {
  const onExpand = vi.fn()
  const onNotice = vi.fn()
  const clock = useTaskbarClock({
    desktop: true,
    onNotice,
    onExpand,
    isControlFocused: () => false,
    focusControl: vi.fn(),
  })
  const [mounted] = vi.mocked(onMounted).mock.lastCall!
  mounted()
  return { clock, onExpand, onNotice }
}

function requestSettings() {
  const listener = listenEvent.mock.calls.find(([event]) => event === settingsEvent)
  expect(listener?.[2]).toEqual({ target: 'main' })
  listener?.[1]({ event: settingsEvent, id: 1, payload: null })
}

beforeEach(() => {
  vi.resetAllMocks()
  listenEvent.mockResolvedValue(vi.fn())
  readStoredPreference.mockReturnValue(null)
  writeStoredPreference.mockReturnValue(true)
})

it('coalesces settings requests during entry into compact mode', async () => {
  const entry = deferred<typeof compactResponse>()
  invokeCommand.mockReturnValueOnce(entry.promise).mockResolvedValueOnce(expandedResponse)
  const { clock, onExpand } = mountTaskbarClock()
  await vi.waitFor(() => expect(clock.taskbarReady.value).toBe(true))

  const entering = clock.setCompact('cover')
  requestSettings()
  requestSettings()
  expect(invokeCommand.mock.calls).toEqual([['set_compact_mode', { mode: 'cover' }]])

  entry.resolve(compactResponse)
  await entering

  expect(invokeCommand.mock.calls).toEqual([
    ['set_compact_mode', { mode: 'cover' }],
    ['set_compact_mode', { mode: null }],
  ])
  expect(clock.compact.value).toBeNull()
  expect(clock.compactBusy.value).toBe(false)
  expect(onExpand).toHaveBeenCalledOnce()
  expect(writeStoredPreference).toHaveBeenLastCalledWith('pc-timer.compact', 'false')
})

it('reopens the native window without changing preferences when settings are already active', async () => {
  invokeCommand.mockResolvedValueOnce(expandedResponse)
  const { clock, onExpand } = mountTaskbarClock()
  await vi.waitFor(() => expect(clock.taskbarReady.value).toBe(true))

  requestSettings()
  await vi.waitFor(() => expect(clock.compactBusy.value).toBe(false))

  expect(invokeCommand.mock.calls).toEqual([['set_compact_mode', { mode: null }]])
  expect(writeStoredPreference).not.toHaveBeenCalled()
  expect(onExpand).not.toHaveBeenCalled()
})

it('shows the last cover issue when reopening settings from the tray', async () => {
  const coverIssue = '无法将原时钟与周围按钮安全分开，未覆盖。〔C6〕'
  invokeCommand
    .mockResolvedValueOnce(compactResponse)
    .mockResolvedValueOnce({ ...expandedResponse, coverIssue })
  const { clock, onExpand, onNotice } = mountTaskbarClock()
  await vi.waitFor(() => expect(clock.taskbarReady.value).toBe(true))
  await clock.setCompact('cover')

  expect(onNotice).toHaveBeenLastCalledWith('')
  expect(clock.taskbarTheme.value).toBe('light')
  expect(clock.taskbarAccent.value).toBe(compactResponse.appearance.accent)

  requestSettings()
  await vi.waitFor(() => expect(clock.compact.value).toBeNull())

  expect(onNotice).toHaveBeenLastCalledWith(`上次未能覆盖原时钟：${coverIssue}`)
  expect(onExpand).toHaveBeenCalledOnce()
  expect(clock.compactNotice.value).toBe('')
})

it('leaves the saved compact mode unchanged on a failed restore and permits a retry', async () => {
  invokeCommand
    .mockResolvedValueOnce(compactResponse)
    .mockRejectedValueOnce('恢复失败')
    .mockResolvedValueOnce(expandedResponse)
  const { clock, onExpand } = mountTaskbarClock()
  await vi.waitFor(() => expect(clock.taskbarReady.value).toBe(true))
  await clock.setCompact('transparent')
  writeStoredPreference.mockClear()

  requestSettings()
  await vi.waitFor(() => expect(clock.compactBusy.value).toBe(false))

  expect(clock.compact.value).toBe('transparent')
  expect(clock.compactNotice.value).toBe('恢复失败')
  expect(writeStoredPreference).not.toHaveBeenCalled()
  expect(onExpand).not.toHaveBeenCalled()

  requestSettings()
  await vi.waitFor(() => expect(clock.compactBusy.value).toBe(false))

  expect(clock.compact.value).toBeNull()
  expect(onExpand).toHaveBeenCalledOnce()
  expect(writeStoredPreference).toHaveBeenCalledExactlyOnceWith('pc-timer.compact', 'false')
})

it('handles a settings request during initialization before restoring saved compact mode', async () => {
  const registration = deferred<() => void>()
  listenEvent.mockResolvedValueOnce(vi.fn()).mockReturnValueOnce(registration.promise)
  readStoredPreference.mockReturnValue('cover')
  invokeCommand.mockResolvedValueOnce(expandedResponse)
  const { clock } = mountTaskbarClock()

  requestSettings()
  expect(invokeCommand).not.toHaveBeenCalled()
  registration.resolve(vi.fn())
  await vi.waitFor(() => expect(clock.taskbarReady.value).toBe(true))

  expect(invokeCommand.mock.calls).toEqual([['set_compact_mode', { mode: null }]])
  expect(clock.compact.value).toBeNull()
  expect(writeStoredPreference).not.toHaveBeenCalled()
})
