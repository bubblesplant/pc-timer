import { describe, expect, it } from 'vite-plus/test'
import {
  formatClock,
  formatOffset,
  formatSystemClock,
  getDefaultTimeZone,
  isValidTimeZone,
  listTimeZones,
} from './clock'

describe('formatClock', () => {
  it('uses the selected time zone and shows midnight as 00:00', () => {
    expect(formatClock(new Date('2026-11-25T16:00:04Z'), 'Asia/Shanghai')).toEqual({
      time: '00:00',
      seconds: '04',
      date: '2026年11月26日 星期四',
      offset: 'UTC+08:00',
      dayKey: '2026-11-26',
    })
  })

  it('updates both wall time and offset at the daylight saving transition', () => {
    expect(formatClock(new Date('2026-03-08T06:59:59Z'), 'America/New_York')).toMatchObject({
      time: '01:59',
      seconds: '59',
      offset: 'UTC-05:00',
    })
    expect(formatClock(new Date('2026-03-08T07:00:00Z'), 'America/New_York')).toMatchObject({
      time: '03:00',
      seconds: '00',
      offset: 'UTC-04:00',
    })
  })

  it('supports quarter-hour offsets', () => {
    expect(formatClock(new Date('2026-11-26T00:00:00Z'), 'Asia/Kathmandu')).toMatchObject({
      time: '05:45',
      offset: 'UTC+05:45',
    })
  })
})

describe('formatSystemClock', () => {
  it('uses the reported Windows offset across midnight', () => {
    const instant = new Date('2026-11-26T01:45:03Z')
    const system = formatSystemClock(instant, -210)
    expect(system).toEqual({
      time: '22:15',
      seconds: '03',
      date: '2026年11月25日 星期三',
      offset: 'UTC-03:30',
      dayKey: '2026-11-25',
    })
    expect(formatClock(instant, 'Asia/Shanghai').dayKey).not.toBe(system.dayKey)
    expect(formatOffset(0)).toBe('UTC+00:00')
  })
})

describe('time zone selection', () => {
  it('keeps valid saved aliases without adding invalid values or duplicates', () => {
    const entries = listTimeZones('US/Pacific', 'US/Pacific', 'Invalid/City')
    expect(entries.filter(({ id }) => id === 'US/Pacific')).toHaveLength(1)
    expect(entries.some(({ id }) => id === 'Invalid/City')).toBe(false)
    expect(entries).toContainEqual({ id: 'UTC', label: '协调世界时（UTC）' })
    expect(isValidTimeZone(getDefaultTimeZone())).toBe(true)
    expect(isValidTimeZone(null)).toBe(false)
    expect(isValidTimeZone('+05:45')).toBe(false)
  })
})
