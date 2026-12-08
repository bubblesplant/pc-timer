import type { UpdateProgressEvent } from './useAppUpdate'
import { Channel, invoke } from '@tauri-apps/api/core'
import { beforeEach, expect, it, vi } from 'vite-plus/test'
import { readPreference, writePreference } from '../../lib/preferences'
import { useAppUpdate } from './useAppUpdate'

vi.mock('@tauri-apps/api/core', () => ({
  Channel: class<Payload> {
    onmessage: (event: Payload) => void

    constructor(onmessage: (event: Payload) => void) {
      this.onmessage = onmessage
    }
  },
  invoke: vi.fn(),
}))
vi.mock('../../lib/preferences', () => ({ readPreference: vi.fn(), writePreference: vi.fn() }))

const request = vi.mocked(invoke)
const readStoredPreference = vi.mocked(readPreference)
const writeStoredPreference = vi.mocked(writePreference)
const release = { version: '0.3.11', notes: '修复录屏预览。' }
const preferenceKey = 'pc-timer:auto-check-updates'

function deferred<Result = void>() {
  let finish!: (value: Result) => void
  let fail!: (error: unknown) => void
  const result = new Promise<Result>((resolve, reject) => {
    finish = resolve
    fail = reject
  })
  return { result, finish, fail }
}

function mockStartup(mode: 'installed' | 'portable' = 'installed') {
  return request.mockResolvedValueOnce({ version: '0.3.10', mode }).mockResolvedValueOnce(undefined)
}

function checkResult(revision: number, available: typeof release | null = release) {
  return { revision, available }
}

function scheduledUpdates() {
  const [, args] =
    request.mock.calls.filter(([command]) => command === 'update_schedule').at(-1) ?? []
  const { updates } = args as { updates: Channel<ReturnType<typeof checkResult>> }
  expect(updates).toBeInstanceOf(Channel)
  return updates
}

function sentProgress() {
  const [command, args] = request.mock.lastCall ?? []
  expect(command).toBe('update_install')
  const { progress } = args as { progress: Channel<UpdateProgressEvent> }
  expect(progress).toBeInstanceOf(Channel)
  return progress
}

beforeEach(() => {
  request.mockReset()
  readStoredPreference.mockReset().mockReturnValue(null)
  writeStoredPreference.mockReset().mockReturnValue(true)
})

it('checks once on startup without installing or opening the browser', async () => {
  mockStartup().mockResolvedValueOnce(checkResult(1))
  const update = useAppUpdate(true)

  expect(update.autoCheck.value).toBe(true)
  const first = update.start()
  await Promise.all([first, update.start(), update.checkNow()])
  await update.start()

  expect(update.available.value).toEqual(release)
  expect(update.canInstall.value).toBe(true)
  expect(request.mock.calls).toEqual([
    ['update_info'],
    ['update_schedule', { updates: scheduledUpdates() }],
    ['update_check'],
  ])
})

it('retains manual checks when automatic checks are disabled', async () => {
  readStoredPreference.mockReturnValue('false')
  mockStartup().mockResolvedValueOnce(checkResult(1, null))
  const update = useAppUpdate(true)
  await update.start()

  expect(update.autoCheck.value).toBe(false)
  expect(update.canCheck.value).toBe(true)
  expect(update.checked.value).toBe(false)
  expect(request.mock.calls).toEqual([['update_info'], ['update_schedule', { updates: null }]])
  await update.checkNow()
  expect(update.checked.value).toBe(true)
  expect(update.available.value).toBeNull()
  expect(request.mock.calls).toEqual([
    ['update_info'],
    ['update_schedule', { updates: null }],
    ['update_check'],
  ])
})

it('starts and stops the schedule before persisting each change', async () => {
  readStoredPreference.mockReturnValue('false')
  mockStartup()
  const update = useAppUpdate(true)
  await update.start()

  const enabling = deferred()
  request.mockReturnValueOnce(enabling.result)
  const enabled = update.setAutoCheck(true)
  const updates = scheduledUpdates()
  expect(writeStoredPreference).not.toHaveBeenCalled()
  enabling.finish()
  await enabled
  expect(update.autoCheck.value).toBe(true)

  const disabling = deferred()
  request.mockReturnValueOnce(disabling.result)
  const disabled = update.setAutoCheck(false)
  expect(writeStoredPreference).toHaveBeenCalledTimes(1)
  disabling.finish()
  await disabled
  expect(update.autoCheck.value).toBe(false)

  expect(writeStoredPreference.mock.calls).toEqual([
    [preferenceKey, 'true'],
    [preferenceKey, 'false'],
  ])
  expect(request.mock.calls).toEqual([
    ['update_info'],
    ['update_schedule', { updates: null }],
    ['update_schedule', { updates }],
    ['update_schedule', { updates: null }],
  ])
})

it('does not save a preference if applying the schedule fails', async () => {
  readStoredPreference.mockReturnValue('false')
  mockStartup()
  const update = useAppUpdate(true)
  await update.start()

  request.mockRejectedValueOnce({ message: '无法启动自动检查。' })
  await update.setAutoCheck(true)
  expect(scheduledUpdates()).toBeInstanceOf(Channel)
  expect(writeStoredPreference).not.toHaveBeenCalled()

  request.mockResolvedValueOnce(checkResult(1))
  await update.checkNow()
  expect(update.available.value).toEqual(release)
})

it('only applies the newest result across scheduled and manual checks', async () => {
  const manual = deferred<ReturnType<typeof checkResult>>()
  mockStartup().mockResolvedValueOnce(checkResult(1, null)).mockReturnValueOnce(manual.result)
  const update = useAppUpdate(true)
  await update.start()
  const updates = scheduledUpdates()
  const checking = update.checkNow()

  updates.onmessage(checkResult(3))
  manual.finish(checkResult(2, null))
  await checking
  updates.onmessage(checkResult(2, null))
  expect(update.checked.value).toBe(true)
  expect(update.available.value).toEqual(release)

  request.mockResolvedValueOnce(checkResult(4, null))
  await update.checkNow()
  updates.onmessage(checkResult(3))
  expect(update.checked.value).toBe(true)
  expect(update.available.value).toBeNull()
  expect(request.mock.calls.map(([command]) => command)).toEqual([
    'update_info',
    'update_schedule',
    'update_check',
    'update_check',
    'update_check',
  ])
})

it('allows a portable build to check and open downloads but never install', async () => {
  mockStartup('portable').mockResolvedValueOnce(checkResult(1))
  const update = useAppUpdate(true)
  await update.start()

  expect(update.available.value).toEqual(release)
  expect(update.canInstall.value).toBe(false)
  await update.install()
  await update.openDownloads()
  expect(request.mock.calls).toEqual([
    ['update_info'],
    ['update_schedule', { updates: scheduledUpdates() }],
    ['update_check'],
    ['update_download_page'],
  ])
})

it('lets a failed startup check be retried manually', async () => {
  mockStartup()
    .mockRejectedValueOnce({ message: '网络连接失败。' })
    .mockResolvedValueOnce(checkResult(1))
  const update = useAppUpdate(true)
  await update.start()

  expect(update.pending.value).toBeNull()
  expect(update.checked.value).toBe(false)
  expect(update.available.value).toBeNull()
  await update.checkNow()
  expect(update.error.value).toBe('')
  expect(update.available.value).toEqual(release)
})

it('tracks real progress and the separate verification and installation stages', async () => {
  const installing = deferred()
  mockStartup().mockResolvedValueOnce(checkResult(1)).mockReturnValueOnce(installing.result)
  const update = useAppUpdate(true)
  await update.start()

  const operation = update.install()
  const progress = sentProgress()
  expect(update.installProgress.value).toBeNull()
  expect(update.downloadPercent.value).toBeUndefined()

  const unknownSize = { phase: 'downloading', downloadedBytes: 200, totalBytes: null } as const
  progress.onmessage(unknownSize)
  expect(update.installProgress.value).toEqual(unknownSize)
  expect(update.downloadPercent.value).toBeUndefined()

  progress.onmessage({ phase: 'downloading', downloadedBytes: 1, totalBytes: 0 })
  expect(update.downloadPercent.value).toBeUndefined()
  progress.onmessage({ phase: 'downloading', downloadedBytes: 999, totalBytes: 1000 })
  expect(update.downloadPercent.value).toBe(99)
  progress.onmessage({ phase: 'downloading', downloadedBytes: 1000, totalBytes: 1000 })
  expect(update.downloadPercent.value).toBe(100)

  progress.onmessage({ phase: 'verifying' })
  expect(update.installProgress.value).toEqual({ phase: 'verifying' })
  expect(update.downloadPercent.value).toBeUndefined()
  progress.onmessage({ phase: 'installing' })
  expect(update.installProgress.value).toEqual({ phase: 'installing' })
  expect(update.pending.value).toBe('install')

  installing.finish()
  await operation
  progress.onmessage({ phase: 'installing' })
  expect(update.installProgress.value).toBeNull()
  expect(update.pending.value).toBeNull()
})

it('retains the candidate on failure and ignores old progress when retrying', async () => {
  const installing = deferred()
  const retrying = deferred()
  mockStartup()
    .mockResolvedValueOnce(checkResult(1))
    .mockReturnValueOnce(installing.result)
    .mockReturnValueOnce(retrying.result)
  const update = useAppUpdate(true)
  await update.start()
  const updates = scheduledUpdates()

  const first = update.install()
  const firstProgress = sentProgress()
  firstProgress.onmessage({ phase: 'downloading', downloadedBytes: 256, totalBytes: 1024 })
  expect(update.downloadPercent.value).toBe(25)
  expect(update.pending.value).toBe('install')
  await Promise.all([update.install(), update.openDownloads(), update.checkNow()])
  expect(request.mock.calls).toEqual([
    ['update_info'],
    ['update_schedule', { updates }],
    ['update_check'],
    ['update_install', { progress: firstProgress }],
  ])
  installing.fail({ message: '请先保存录屏。' })
  await first

  expect(update.pending.value).toBeNull()
  expect(update.installProgress.value).toBeNull()
  expect(update.error.value).toBe('请先保存录屏。')
  expect(update.canInstall.value).toBe(true)
  updates.onmessage(checkResult(2))
  expect(update.error.value).toBe('请先保存录屏。')
  expect(update.available.value).toEqual(release)

  const retry = update.install()
  const retryProgress = sentProgress()
  expect(retryProgress).not.toBe(firstProgress)
  expect(update.error.value).toBe('')
  firstProgress.onmessage({ phase: 'verifying' })
  expect(update.installProgress.value).toBeNull()
  retryProgress.onmessage({ phase: 'downloading', downloadedBytes: 512, totalBytes: 1024 })
  expect(update.downloadPercent.value).toBe(50)
  retrying.finish()
  await retry
  expect(update.installProgress.value).toBeNull()
})

it('reports actual download speed even without a total and clears it on failure', async () => {
  const installing = deferred()
  mockStartup().mockResolvedValueOnce(checkResult(1)).mockReturnValueOnce(installing.result)
  const update = useAppUpdate(true)
  await update.start()

  vi.useFakeTimers({ toFake: ['performance', 'setInterval', 'clearInterval'] })
  const operation = update.install()
  try {
    const progress = sentProgress()
    progress.onmessage({ phase: 'downloading', downloadedBytes: 100_000, totalBytes: null })
    expect(update.downloadBytesPerSecond.value).toBeNull()

    vi.advanceTimersByTime(250)
    progress.onmessage({ phase: 'downloading', downloadedBytes: 600_000, totalBytes: null })
    vi.advanceTimersByTime(250)
    expect(update.downloadBytesPerSecond.value).toBe(1_000_000)
    expect(update.downloadPercent.value).toBeUndefined()

    vi.advanceTimersByTime(500)
    expect(update.downloadBytesPerSecond.value).toBe(0)

    progress.onmessage({ phase: 'downloading', downloadedBytes: 1_600_000, totalBytes: 4_000_000 })
    vi.advanceTimersByTime(500)
    expect(update.downloadBytesPerSecond.value).toBe(2_000_000)
    expect(update.downloadPercent.value).toBe(40)

    installing.fail({ message: '网络连接失败。' })
    await operation
    expect(update.downloadBytesPerSecond.value).toBeNull()
    expect(vi.getTimerCount()).toBe(0)
  } finally {
    installing.finish()
    await operation
    vi.useRealTimers()
  }
})

it('does not contact the updater for the browser preview or when updates are unavailable', async () => {
  const browser = useAppUpdate(false)
  await browser.start()
  await browser.setAutoCheck(true)
  await browser.checkNow()
  await browser.openDownloads()
  expect(request).not.toHaveBeenCalled()

  request.mockResolvedValueOnce({ version: '0.3.10', mode: 'unavailable' })
  const desktop = useAppUpdate(true)
  await desktop.start()
  await desktop.setAutoCheck(false)
  await desktop.checkNow()
  expect(desktop.canCheck.value).toBe(false)
  expect(desktop.canInstall.value).toBe(false)
  expect(request.mock.calls).toEqual([['update_info']])
})

it('reports when the automatic check preference could not be saved', async () => {
  readStoredPreference.mockReturnValue('false')
  writeStoredPreference.mockReturnValue(false)
  mockStartup()
  const update = useAppUpdate(true)
  await update.start()

  await update.setAutoCheck(true)
  expect(update.autoCheck.value).toBe(true)
  expect(update.preferenceWarning.value).toContain('无法保存')
})
