import type { Ref } from 'vue'
import { computed, onMounted, ref } from 'vue'
import {
  formatClock,
  getDefaultTimeZone,
  getTimeZoneLabel,
  isValidTimeZone,
  listTimeZones,
} from '../../lib/clock'
import { readPreference, writePreference } from '../../lib/preferences'

const homeKey = 'pc-timer.home-zone'

export function useHomeTimeZone(instant: Ref<Date>) {
  const initialTimeZone = getDefaultTimeZone()
  const savedTimeZone = readPreference(homeKey)
  const hasSavedTimeZone = isValidTimeZone(savedTimeZone)
  const homeTimeZone = ref(hasSavedTimeZone ? savedTimeZone : initialTimeZone)
  const homeClock = computed(() => formatClock(instant.value, homeTimeZone.value))
  const homeLabel = computed(() => getTimeZoneLabel(homeTimeZone.value))
  const homeOptions = computed(() => listTimeZones(homeTimeZone.value, initialTimeZone))

  function saveHomeTimeZone(id: string): string {
    homeTimeZone.value = id
    return writePreference(homeKey, id)
      ? '已保存真实时区。'
      : '真实时区已更新，但无法保存到下次启动。'
  }

  onMounted(() => {
    if (!hasSavedTimeZone) {
      writePreference(homeKey, homeTimeZone.value)
    }
  })

  return { initialTimeZone, homeTimeZone, homeClock, homeLabel, homeOptions, saveHomeTimeZone }
}
