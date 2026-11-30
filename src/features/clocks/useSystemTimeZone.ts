import type { Ref } from 'vue'
import type { TimeZoneOption } from '../../lib/clock'
import { invoke } from '@tauri-apps/api/core'
import { computed, ref } from 'vue'
import { formatClock, formatSystemClock, getTimeZoneLabel } from '../../lib/clock'

interface SystemTimeZone {
  id: string
  offsetMinutes: number
}

export function useSystemTimeZone(desktop: boolean, instant: Ref<Date>, initialTimeZone: string) {
  const systemTimeZone = ref<SystemTimeZone | null>(null)
  const systemOptions = ref<TimeZoneOption[]>([])
  const systemReadFailed = ref(false)
  const loadingOptions = ref(false)
  const systemClock = computed(() => {
    if (!desktop) {
      return formatClock(instant.value, initialTimeZone)
    }
    return systemTimeZone.value
      ? formatSystemClock(instant.value, systemTimeZone.value.offsetMinutes)
      : null
  })
  const systemLabel = computed(() => {
    if (!desktop) {
      return getTimeZoneLabel(initialTimeZone)
    }
    const currentId = systemTimeZone.value?.id
    const option = systemOptions.value.find((zone) => zone.id === currentId)
    return option?.label.replace(/^\(UTC[^)]*\)\s*/i, '') || currentId || 'Windows'
  })
  let systemRead = 0
  let optionsRequest: Promise<void> | undefined

  async function refreshSystemClock(): Promise<void> {
    if (!desktop) {
      return
    }
    const request = ++systemRead
    try {
      const zone = await invoke<SystemTimeZone>('get_system_time_zone')
      if (request === systemRead) {
        systemTimeZone.value = zone
        systemReadFailed.value = false
      }
    } catch {
      if (request === systemRead) {
        systemTimeZone.value = null
        systemReadFailed.value = true
      }
    }
  }

  function loadSystemOptions(): Promise<void> {
    if (optionsRequest) {
      return optionsRequest
    }
    if (!desktop || systemOptions.value.length) {
      return Promise.resolve()
    }
    optionsRequest = invoke<TimeZoneOption[]>('list_system_time_zones')
      .then((options) => {
        systemOptions.value = options
      })
      .finally(() => {
        optionsRequest = undefined
        loadingOptions.value = false
      })
    loadingOptions.value = true
    return optionsRequest
  }

  function saveSystemTimeZone(id: string): Promise<void> {
    return invoke('set_system_time_zone', { id })
  }

  function openWindowsSettings(): Promise<void> {
    return invoke('open_time_zone_settings')
  }

  return {
    systemTimeZone,
    systemOptions,
    systemReadFailed,
    systemClock,
    systemLabel,
    loadingOptions,
    refreshSystemClock,
    loadSystemOptions,
    saveSystemTimeZone,
    openWindowsSettings,
  }
}
