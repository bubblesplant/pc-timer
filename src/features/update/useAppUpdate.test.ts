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

function deferredInstall() {
  let finish!: () => void
  let fail!: (error: unknown) => void
  const result = new Promise<void>((resolve, reject) => {
    finish = resolve
    fail = reject
  })
  return { result, finish, fail }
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
  request
    .mockResolvedValueOnce({ version: '0.3.10', mode: 'installed' })
    .mockResolvedValueOnce(release)
  const update = useAppUpdate(true)

  expect(update.autoCheck.value).toBe(true)
  const first = update.start()
  await Promise.all([first, update.start(), update.checkNow()])
  await update.start()

  expect(update.available.value).toEqual(release)
  expect(update.canInstall.value).toBe(true)
  expect(request.mock.calls).toEqual([['update_info'], ['update_check']])
})

it('retains manual checks when automatic checks are disabled', async () => {
  readStoredPreference.mockReturnValue('false')
  request
    .mockResolvedValueOnce({ version: '0.3.10', mode: 'installed' })
    .mockResolvedValueOnce(null)
  const update = useAppUpdate(true)
  await update.start()

  expect(update.autoCheck.value).toBe(false)
  expect(update.canCheck.value).toBe(true)
  expect(update.checked.value).toBe(false)
  expect(request.mock.calls).toEqual([['update_info']])
  await update.checkNow()
  expect(update.checked.value).toBe(true)
  expect(update.available.value).toBeNull()

  update.setAutoCheck(true)
  update.setAutoCheck(false)
  expect(writeStoredPreference.mock.calls).toEqual([
    [preferenceKey, 'true'],
    [preferenceKey, 'false'],
  ])
  expect(request.mock.calls).toEqual([['update_info'], ['update_check']])
})

it('allows a portable build to check and open downloads but never install', async () => {
  request
    .mockResolvedValueOnce({ version: '0.3.10', mode: 'portable' })
    .mockResolvedValueOnce(release)
  const update = useAppUpdate(true)
  await update.start()

  expect(update.available.value).toEqual(release)
  expect(update.canInstall.value).toBe(false)
  await update.install()
  await update.openDownloads()
  expect(request.mock.calls).toEqual([['update_info'], ['update_check'], ['update_download_page']])
})

it('lets a failed background check be retried manually', async () => {
  request
    .mockResolvedValueOnce({ version: '0.3.10', mode: 'installed' })
    .mockRejectedValueOnce({ message: '网络连接失败。' })
    .mockResolvedValueOnce(release)
  const update = useAppUpdate(true)
  await update.start()

  expect(update.pending.value).toBeNull()
  expect(update.checked.value).toBe(false)
  expect(update.error.value).toBe('网络连接失败。')
  expect(update.available.value).toBeNull()
  await update.checkNow()
  expect(update.error.value).toBe('')
  expect(update.available.value).toEqual(release)
})

it('tracks real progress and the separate verification and installation stages', async () => {
  const installing = deferredInstall()
  request
    .mockResolvedValueOnce({ version: '0.3.10', mode: 'installed' })
    .mockResolvedValueOnce(release)
    .mockReturnValueOnce(installing.result)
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
  const installing = deferredInstall()
  const retrying = deferredInstall()
  request
    .mockResolvedValueOnce({ version: '0.3.10', mode: 'installed' })
    .mockResolvedValueOnce(release)
    .mockReturnValueOnce(installing.result)
    .mockReturnValueOnce(retrying.result)
  const update = useAppUpdate(true)
  await update.start()

  const first = update.install()
  const firstProgress = sentProgress()
  firstProgress.onmessage({ phase: 'downloading', downloadedBytes: 256, totalBytes: 1024 })
  expect(update.downloadPercent.value).toBe(25)
  expect(update.pending.value).toBe('install')
  await Promise.all([update.install(), update.openDownloads(), update.checkNow()])
  expect(request.mock.calls).toEqual([
    ['update_info'],
    ['update_check'],
    ['update_install', { progress: firstProgress }],
  ])
  installing.fail({ message: '请先保存录屏。' })
  await first

  expect(update.pending.value).toBeNull()
  expect(update.installProgress.value).toBeNull()
  expect(update.error.value).toBe('请先保存录屏。')
  expect(update.canInstall.value).toBe(true)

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

it('does not contact the updater for the browser preview or when updates are unavailable', async () => {
  const browser = useAppUpdate(false)
  await browser.start()
  await browser.checkNow()
  await browser.openDownloads()
  expect(request).not.toHaveBeenCalled()

  request.mockResolvedValueOnce({ version: '0.3.10', mode: 'unavailable' })
  const desktop = useAppUpdate(true)
  await desktop.start()
  await desktop.checkNow()
  expect(desktop.canCheck.value).toBe(false)
  expect(desktop.canInstall.value).toBe(false)
  expect(request.mock.calls).toEqual([['update_info']])
})

it('reports when the automatic check preference could not be saved', async () => {
  readStoredPreference.mockReturnValue('false')
  writeStoredPreference.mockReturnValue(false)
  request.mockResolvedValueOnce({ version: '0.3.10', mode: 'installed' })
  const update = useAppUpdate(true)
  await update.start()

  update.setAutoCheck(true)
  expect(update.autoCheck.value).toBe(true)
  expect(update.preferenceWarning.value).toContain('无法保存')
})
