import { readonly, ref } from 'vue'
import { readPreference, writePreference } from '../../lib/preferences'

export const appearanceThemes = [
  { id: 'paper', label: '云上手账' },
  { id: 'mint', label: '薄荷青' },
  { id: 'blue', label: '雾海蓝' },
  { id: 'lavender', label: '暮光紫' },
  { id: 'dark', label: '深夜墨' },
] as const

export type AppearanceTheme = (typeof appearanceThemes)[number]['id']

const preferenceKey = 'pc-timer.theme'
const defaultTheme: AppearanceTheme = 'mint'
const theme = ref<AppearanceTheme>(defaultTheme)
export const appearanceTheme = readonly(theme)

function applyTheme(next: AppearanceTheme) {
  document.documentElement.dataset.theme = next
  theme.value = next
}

function restoreTheme() {
  const saved = readPreference(preferenceKey)
  applyTheme(appearanceThemes.find(({ id }) => id === saved)?.id ?? defaultTheme)
}

export function initializeAppearance() {
  restoreTheme()
  window.addEventListener('storage', (event) => {
    if (event.key === preferenceKey || event.key === null) restoreTheme()
  })
}

export function selectAppearanceTheme(next: AppearanceTheme) {
  applyTheme(next)
  return writePreference(preferenceKey, next)
}
