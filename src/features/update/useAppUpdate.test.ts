import type { UpdateProgressEvent } from './useAppUpdate'
import { Channel, invoke } from '@tauri-apps/api/core'
import { beforeEach, expect, it, vi } from 'vite-plus/test'
import { readPreference, writePreference } from '../../lib/preferences'
import { useAppUpdate } from './useAppUpdate'
import { useUpdateShortcut } from './useUpdateShortcut'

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
const release = { version: '0.3.11', notes: '修复录屏预览。', ready: false }
const preferenceKey = 'pc-timer:auto-check-updates'
const autoDownloadKey = 'pc-timer:auto-download-updates'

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

function sentProgress(command: 'update_download' | 'update_install' = 'update_download') {
  const [actualCommand, args] = request.mock.lastCall ?? []
  expect(actualCommand).toBe(command)
  expect(args).toMatchObject({ version: release.version })
  const { progress } = args as { progress: Channel<UpdateProgressEvent> }
  expect(progress).toBeInstanceOf(Channel)
  return progress
}

beforeEach(() => {
  request.mockReset()
  readStoredPreference.mockReset().mockReturnValue(null)
  writeStoredPreference.mockReset().mockReturnValue(true)
})

it('checks on startup and in the background without downloading by default', async () => {
  mockStartup().mockResolvedValueOnce(checkResult(1))
  const update = useAppUpdate(true)

  expect(update.autoCheck.value).toBe(true)
  expect(update.autoDownload.value).toBe(false)
  const first = update.start()
  await Promise.all([first, update.start(), update.checkNow()])
  await update.start()

  expect(update.available.value).toEqual(release)
  expect(update.canInstall.value).toBe(true)
  scheduledUpdates().onmessage(checkResult(2, { ...release, version: '0.3.12' }))
  expect(update.available.value?.version).toBe('0.3.12')
  expect(request.mock.calls).toEqual([
    ['update_info'],
    ['update_schedule', { updates: scheduledUpdates() }],
    ['update_check'],
  ])
})

it('downloads on startup when opted in without installing the verified package', async () => {
  readStoredPreference.mockImplementation((key) => (key === autoDownloadKey ? 'true' : null))
  const complete = deferred<ReturnType<typeof checkResult>>()
  mockStartup().mockResolvedValueOnce(checkResult(1)).mockReturnValueOnce(complete.result)
  const update = useAppUpdate(true)
  const shortcut = useUpdateShortcut(update)
  await update.start()

  expect(update.autoDownload.value).toBe(true)
  const progress = sentProgress()
  expect(update.pending.value).toBe('install')
  expect(update.installing.value).toBe(false)
  expect(shortcut.state.value).toBe('downloading')
  complete.finish(checkResult(3, { ...release, ready: true }))
  await complete.result
  expect(shortcut.state.value).toBe('restart')

  scheduledUpdates().onmessage(checkResult(2))
  scheduledUpdates().onmessage(checkResult(4, { ...release, ready: true }))
  expect(update.ready.value).toBe(true)
  expect(shortcut.state.value).toBe('restart')
  expect(update.pending.value).toBeNull()
  expect(request.mock.calls).toEqual([
    ['update_info'],
    ['update_schedule', { updates: scheduledUpdates() }],
    ['update_check'],
    ['update_download', { version: release.version, progress }],
  ])
})

it('downloads an already known update when enabled and stops future downloads when unchecked', async () => {
  const complete = deferred<ReturnType<typeof checkResult>>()
  mockStartup().mockResolvedValueOnce(checkResult(1)).mockReturnValueOnce(complete.result)
  const update = useAppUpdate(true)
  await update.start()

  update.setAutoDownload(true)
  const progress = sentProgress()
  update.setAutoDownload(false)
  expect(writeStoredPreference.mock.calls).toEqual([
    [autoDownloadKey, 'true'],
    [autoDownloadKey, 'false'],
  ])
  expect(update.autoCheck.value).toBe(true)
  expect(update.pending.value).toBe('install')
  complete.finish(checkResult(2, { ...release, ready: true }))
  await complete.result
  expect(update.ready.value).toBe(true)

  scheduledUpdates().onmessage(checkResult(3, { ...release, version: '0.3.12' }))
  expect(update.available.value?.version).toBe('0.3.12')
  expect(update.ready.value).toBe(false)
  expect(request.mock.calls).toEqual([
    ['update_info'],
    ['update_schedule', { updates: scheduledUpdates() }],
    ['update_check'],
    ['update_download', { version: release.version, progress }],
  ])
})

it('retries automatic downloading on a fresh hourly result but not the same check', async () => {
  readStoredPreference.mockImplementation((key) => (key === autoDownloadKey ? 'true' : null))
  mockStartup()
    .mockResolvedValueOnce(checkResult(1, null))
    .mockRejectedValueOnce({ message: '无法访问 GitHub。' })
    .mockResolvedValueOnce(checkResult(4, { ...release, ready: true }))
  const update = useAppUpdate(true)
  await update.start()
  const updates = scheduledUpdates()

  updates.onmessage(checkResult(2))
  await vi.waitFor(() => expect(update.error.value).toBe('无法访问 GitHub。'))
  expect(update.ready.value).toBe(false)
  updates.onmessage(checkResult(2))
  expect(request.mock.calls.filter(([command]) => command === 'update_download')).toHaveLength(1)

  updates.onmessage(checkResult(3))
  await vi.waitFor(() => expect(update.ready.value).toBe(true))
  expect(update.error.value).toBe('')
  expect(request.mock.calls.filter(([command]) => command === 'update_download')).toHaveLength(2)
  expect(request.mock.calls.some(([command]) => command === 'update_install')).toBe(false)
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
  const shortcut = useUpdateShortcut(update)
  await update.start()
  expect(shortcut.state.value).toBeNull()
  await shortcut.activate()
  const updates = scheduledUpdates()
  const checking = update.checkNow()

  updates.onmessage(checkResult(3))
  manual.finish(checkResult(2, null))
  await checking
  updates.onmessage(checkResult(2, null))
  expect(update.checked.value).toBe(true)
  expect(update.available.value).toEqual(release)
  expect(shortcut.state.value).toBe('download')

  request.mockResolvedValueOnce(checkResult(4, null))
  await update.checkNow()
  updates.onmessage(checkResult(3))
  expect(update.checked.value).toBe(true)
  expect(update.available.value).toBeNull()
  expect(shortcut.state.value).toBeNull()
  expect(request.mock.calls.map(([command]) => command)).toEqual([
    'update_info',
    'update_schedule',
    'update_check',
    'update_check',
    'update_check',
  ])
})

it('lets portable builds check and open downloads but never fetch or install in-app', async () => {
  readStoredPreference.mockImplementation((key) => (key === autoDownloadKey ? 'true' : null))
  mockStartup('portable').mockResolvedValueOnce(checkResult(1))
  const update = useAppUpdate(true)
  const shortcut = useUpdateShortcut(update)
  await update.start()

  expect(update.available.value).toEqual(release)
  expect(update.canAutoDownload.value).toBe(false)
  expect(update.canInstall.value).toBe(false)
  expect(shortcut.state.value).toBe('portable')
  await update.download()
  await update.install()
  await shortcut.activate()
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

it('starts downloading on the first shortcut click and only installs after an explicit restart click', async () => {
  const downloading = deferred<ReturnType<typeof checkResult>>()
  const installing = deferred()
  mockStartup()
    .mockResolvedValueOnce(checkResult(1))
    .mockReturnValueOnce(downloading.result)
    .mockReturnValueOnce(installing.result)
  const update = useAppUpdate(true)
  const shortcut = useUpdateShortcut(update)
  await update.start()

  await update.install()
  expect(request.mock.lastCall).toEqual(['update_check'])
  expect(shortcut.state.value).toBe('download')
  const initialCallCount = request.mock.calls.length
  const operation = shortcut.activate()
  const progress = sentProgress()
  const downloadCallCount = initialCallCount + 1
  expect(shortcut.state.value).toBe('downloading')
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
  expect(shortcut.state.value).toBe('downloading')
  const whileDownloading = shortcut.activate()

  progress.onmessage({ phase: 'verifying' })
  expect(shortcut.state.value).toBe('verifying')
  expect(update.installProgress.value).toEqual({ phase: 'verifying' })
  expect(update.downloadPercent.value).toBeUndefined()
  const whileVerifying = shortcut.activate()
  expect(request.mock.calls).toHaveLength(downloadCallCount)
  downloading.finish(checkResult(2, { ...release, ready: true }))
  await Promise.all([operation, whileDownloading, whileVerifying])
  expect(shortcut.state.value).toBe('restart')
  expect(request.mock.calls).toHaveLength(downloadCallCount)
  expect(update.ready.value).toBe(true)
  expect(update.installProgress.value).toBeNull()
  expect(update.pending.value).toBeNull()

  const restart = shortcut.activate()
  const installEvents = sentProgress('update_install')
  expect(shortcut.state.value).toBe('installing')
  const whileInstalling = shortcut.activate()
  expect(request.mock.calls).toHaveLength(downloadCallCount + 1)
  installEvents.onmessage({ phase: 'installing' })
  expect(update.installProgress.value).toEqual({ phase: 'installing' })
  expect(update.pending.value).toBe('install')
  expect(update.installing.value).toBe(true)

  installing.finish()
  await Promise.all([restart, whileInstalling])
  installEvents.onmessage({ phase: 'installing' })
  expect(update.installProgress.value).toBeNull()
  expect(update.pending.value).toBeNull()
})

it('keeps the verified package if installation is cancelled or blocked by other tools', async () => {
  mockStartup()
    .mockResolvedValueOnce(checkResult(1))
    .mockResolvedValueOnce(checkResult(2, { ...release, ready: true }))
    .mockRejectedValueOnce({ message: '请先保存录屏。' })
    .mockResolvedValueOnce(undefined)
  const update = useAppUpdate(true)
  await update.start()
  await update.download()
  await update.install()

  expect(update.ready.value).toBe(true)
  expect(update.error.value).toBe('请先保存录屏。')
  await update.download()
  await update.install()
  expect(update.error.value).toBe('')
  expect(request.mock.calls.map(([command]) => command)).toEqual([
    'update_info',
    'update_schedule',
    'update_check',
    'update_download',
    'update_install',
    'update_install',
  ])
})

it('retains the candidate on failure and ignores old progress when retrying', async () => {
  const downloading = deferred<ReturnType<typeof checkResult>>()
  const retrying = deferred<ReturnType<typeof checkResult>>()
  mockStartup()
    .mockResolvedValueOnce(checkResult(1))
    .mockReturnValueOnce(downloading.result)
    .mockReturnValueOnce(retrying.result)
  const update = useAppUpdate(true)
  const shortcut = useUpdateShortcut(update)
  await update.start()
  const updates = scheduledUpdates()

  const first = shortcut.activate()
  const firstProgress = sentProgress()
  firstProgress.onmessage({ phase: 'downloading', downloadedBytes: 256, totalBytes: 1024 })
  expect(update.downloadPercent.value).toBe(25)
  expect(update.pending.value).toBe('install')
  await Promise.all([
    update.download(),
    update.install(),
    update.openDownloads(),
    update.checkNow(),
  ])
  expect(request.mock.calls).toEqual([
    ['update_info'],
    ['update_schedule', { updates }],
    ['update_check'],
    ['update_download', { version: release.version, progress: firstProgress }],
  ])
  downloading.fail({ message: '网络连接失败。' })
  await first

  expect(update.pending.value).toBeNull()
  expect(update.installProgress.value).toBeNull()
  expect(update.error.value).toBe('网络连接失败。')
  expect(update.canInstall.value).toBe(true)
  expect(shortcut.state.value).toBe('download')
  updates.onmessage(checkResult(2))
  expect(update.error.value).toBe('网络连接失败。')
  expect(update.available.value).toEqual(release)

  const retry = shortcut.activate()
  const retryProgress = sentProgress()
  expect(retryProgress).not.toBe(firstProgress)
  expect(update.error.value).toBe('')
  firstProgress.onmessage({ phase: 'verifying' })
  expect(update.installProgress.value).toBeNull()
  retryProgress.onmessage({ phase: 'downloading', downloadedBytes: 512, totalBytes: 1024 })
  expect(update.downloadPercent.value).toBe(50)
  retrying.finish(checkResult(3, { ...release, ready: true }))
  await retry
  expect(update.installProgress.value).toBeNull()
  expect(shortcut.state.value).toBe('restart')
})

it('reports actual download speed even without a total and clears it on failure', async () => {
  const downloading = deferred<ReturnType<typeof checkResult>>()
  mockStartup().mockResolvedValueOnce(checkResult(1)).mockReturnValueOnce(downloading.result)
  const update = useAppUpdate(true)
  await update.start()

  vi.useFakeTimers({ toFake: ['performance', 'setInterval', 'clearInterval'] })
  const operation = update.download()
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

    downloading.fail({ message: '网络连接失败。' })
    await operation
    expect(update.downloadBytesPerSecond.value).toBeNull()
    expect(vi.getTimerCount()).toBe(0)
  } finally {
    downloading.finish(checkResult(2, { ...release, ready: true }))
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

it('uses the new download preference for the current run if storage is unavailable', async () => {
  writeStoredPreference.mockReturnValue(false)
  mockStartup().mockResolvedValueOnce(checkResult(1, null))
  const update = useAppUpdate(true)
  await update.start()

  update.setAutoDownload(true)
  expect(update.autoDownload.value).toBe(true)
  expect(update.preferenceWarning.value).toContain('无法保存自动下载设置')
  expect(request.mock.lastCall).toEqual(['update_check'])
})
