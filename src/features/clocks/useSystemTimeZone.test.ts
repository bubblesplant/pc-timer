import { invoke } from '@tauri-apps/api/core'
import { beforeEach, expect, it, vi } from 'vite-plus/test'
import { ref } from 'vue'
import { useSystemTimeZone } from './useSystemTimeZone'

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn() }))

const invokeCommand = vi.mocked(invoke)
const instant = new Date('2026-11-26T00:00:00Z')

beforeEach(() => {
  invokeCommand.mockReset()
})

it('shares a failed list request with the picker and caches a successful retry', async () => {
  const error = new Error('Cannot read Windows time zones')
  const options = [{ id: 'China Standard Time', label: '(UTC+08:00) 北京' }]
  invokeCommand.mockRejectedValueOnce(error).mockResolvedValueOnce(options)
  const clock = useSystemTimeZone(true, ref(instant), 'UTC')

  const prefetch = clock.loadSystemOptions()
  const picker = clock.loadSystemOptions()
  expect(picker).toBe(prefetch)
  expect(clock.loadingOptions.value).toBe(true)
  await expect(picker).rejects.toBe(error)
  expect(clock.loadingOptions.value).toBe(false)
  expect(clock.systemOptions.value).toEqual([])

  await clock.loadSystemOptions()
  await clock.loadSystemOptions()
  expect(clock.systemOptions.value).toEqual(options)
  expect(clock.loadingOptions.value).toBe(false)
  expect(invokeCommand.mock.calls).toEqual([['list_system_time_zones'], ['list_system_time_zones']])
})

it('ignores an older refresh failure after reading the current time zone', async () => {
  let rejectEarlier!: (reason: Error) => void
  const earlier = new Promise<never>((_, reject) => {
    rejectEarlier = reject
  })
  const current = { id: 'China Standard Time', offsetMinutes: 480 }
  invokeCommand.mockReturnValueOnce(earlier).mockResolvedValueOnce(current)
  const clock = useSystemTimeZone(true, ref(instant), 'UTC')

  const earlierRefresh = clock.refreshSystemClock()
  await clock.refreshSystemClock()
  rejectEarlier(new Error('Stale Windows read'))
  await earlierRefresh

  expect(clock.systemReadFailed.value).toBe(false)
  expect(clock.systemTimeZone.value).toEqual(current)
})
