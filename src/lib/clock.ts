export interface TimeZoneOption {
  id: string
  label: string
}

export interface ClockReading {
  time: string
  seconds: string
  date: string
  offset: string
  dayKey: string
}

const kolkataLabel = '印度（加尔各答）'

const preferredTimeZones = new Map([
  ['Asia/Shanghai', '北京时间（北京、上海）'],
  ['Asia/Hong_Kong', '香港'],
  ['Asia/Taipei', '台北'],
  ['Asia/Tokyo', '日本（东京）'],
  ['Asia/Seoul', '韩国（首尔）'],
  ['Asia/Singapore', '新加坡'],
  ['Asia/Bangkok', '泰国（曼谷）'],
  ['Asia/Calcutta', kolkataLabel],
  ['Asia/Dubai', '阿联酋（迪拜）'],
  ['Australia/Sydney', '澳大利亚（悉尼）'],
  ['Pacific/Auckland', '新西兰（奥克兰）'],
  ['America/Los_Angeles', '美国西海岸（洛杉矶）'],
  ['America/New_York', '美国东海岸（纽约）'],
  ['Europe/London', '英国（伦敦）'],
  ['Europe/Paris', '法国（巴黎）'],
  ['Europe/Berlin', '德国（柏林）'],
  ['UTC', '协调世界时（UTC）'],
])

const formatters = new Map<string, Intl.DateTimeFormat>()

function getFormatter(timeZone: string): Intl.DateTimeFormat {
  const existing = formatters.get(timeZone)
  if (existing) {
    return existing
  }

  const formatter = new Intl.DateTimeFormat('zh-CN', {
    timeZone,
    calendar: 'gregory',
    numberingSystem: 'latn',
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
    weekday: 'long',
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hourCycle: 'h23',
    timeZoneName: 'longOffset',
  })
  formatters.set(timeZone, formatter)
  return formatter
}

export function isValidTimeZone(value: unknown): value is string {
  if (typeof value !== 'string' || !/^[a-z]/i.test(value)) {
    return false
  }

  try {
    getFormatter(value)
    return true
  } catch {
    return false
  }
}

export function getDefaultTimeZone(): string {
  const timeZone = new Intl.DateTimeFormat().resolvedOptions().timeZone
  const valid = isValidTimeZone(timeZone)
  return valid ? timeZone : 'UTC'
}

export function getTimeZoneLabel(timeZone: string): string {
  if (timeZone === 'Asia/Kolkata') {
    return kolkataLabel
  }
  const knownLabel = preferredTimeZones.get(timeZone)
  return knownLabel ?? (timeZone.split('/').at(-1) ?? timeZone).replaceAll('_', ' ')
}

export function listTimeZones(...include: string[]): TimeZoneOption[] {
  const supportedTimeZones = Intl.supportedValuesOf?.('timeZone') ?? []
  const requestedTimeZones = include.filter(isValidTimeZone)
  const timeZones = new Set([
    ...preferredTimeZones.keys(),
    ...requestedTimeZones,
    ...supportedTimeZones,
  ])
  return [...timeZones].map((id) => ({
    id,
    label: getTimeZoneLabel(id),
  }))
}

export function formatOffset(offsetMinutes: number): string {
  const absoluteMinutes = Math.abs(offsetMinutes)
  const hours = String(Math.floor(absoluteMinutes / 60)).padStart(2, '0')
  const minutes = String(absoluteMinutes % 60).padStart(2, '0')
  const isNegative = offsetMinutes < 0
  return `UTC${isNegative ? '-' : '+'}${hours}:${minutes}`
}

export function formatClock(instant: Date, timeZone = getDefaultTimeZone()): ClockReading {
  const entries = getFormatter(timeZone).formatToParts(instant)
  const parts = Object.fromEntries(entries.map(({ type, value }) => [type, value]))
  return {
    time: `${parts.hour}:${parts.minute}`,
    seconds: parts.second,
    date: `${parts.year}年${Number(parts.month)}月${Number(parts.day)}日 ${parts.weekday}`,
    offset: `UTC${parts.timeZoneName.slice(3) || '+00:00'}`,
    dayKey: `${parts.year.padStart(4, '0')}-${parts.month}-${parts.day}`,
  }
}

export function formatSystemClock(instant: Date, offsetMinutes: number): ClockReading {
  const systemWallTime = new Date(instant.getTime() + offsetMinutes * 60_000)
  return {
    ...formatClock(systemWallTime, 'UTC'),
    offset: formatOffset(offsetMinutes),
  }
}
