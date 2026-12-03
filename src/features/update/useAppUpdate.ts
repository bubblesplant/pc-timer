import { invoke } from '@tauri-apps/api/core'
import { computed, ref, shallowRef } from 'vue'
import { readPreference, writePreference } from '../../lib/preferences'
import { toolboxError } from '../toolbox/toolboxApi'

interface UpdateInfo {
  version: string
  mode: 'installed' | 'portable' | 'unavailable'
}

interface AvailableUpdate {
  version: string
  notes: string | null
}

const autoCheckKey = 'pc-timer:auto-check-updates'

export type UpdateController = ReturnType<typeof useAppUpdate>

export function useAppUpdate(desktop: boolean) {
  const info = shallowRef<UpdateInfo | null>(null)
  const available = shallowRef<AvailableUpdate | null>(null)
  const autoCheck = ref(desktop && readPreference(autoCheckKey) !== 'false')
  const checked = ref(false)
  const pending = ref<'info' | 'check' | 'install' | 'downloads' | null>(null)
  const error = ref('')
  const preferenceWarning = ref('')
  const canCheck = computed(
    () => desktop && info.value !== null && info.value.mode !== 'unavailable',
  )
  const canInstall = computed(() => info.value?.mode === 'installed' && available.value !== null)

  let started = false

  async function checkForUpdate(startup: boolean) {
    if (!desktop || pending.value || info.value?.mode === 'unavailable') return
    pending.value = info.value ? 'check' : 'info'
    error.value = ''
    try {
      info.value ??= await invoke<UpdateInfo>('update_info')
      if (info.value.mode === 'unavailable' || (startup && !autoCheck.value)) return
      pending.value = 'check'
      checked.value = false
      available.value = null
      available.value = await invoke<AvailableUpdate | null>('update_check')
      checked.value = true
    } catch (failure) {
      error.value = toolboxError(
        failure,
        pending.value === 'info' ? '无法读取应用版本。' : '无法检查更新，请检查网络后重试。',
      )
    } finally {
      pending.value = null
    }
  }

  function start() {
    if (started) return
    started = true
    return checkForUpdate(true)
  }

  function setAutoCheck(enabled: boolean) {
    if (!canCheck.value) return
    autoCheck.value = enabled
    preferenceWarning.value = writePreference(autoCheckKey, String(enabled))
      ? ''
      : '无法保存自动检查设置，本次运行仍会保留你的选择。'
  }

  async function perform(action: 'install' | 'downloads') {
    if (!desktop || pending.value || (action === 'install' && !canInstall.value)) return
    pending.value = action
    error.value = ''
    try {
      await invoke(action === 'install' ? 'update_install' : 'update_download_page')
    } catch (failure) {
      error.value = toolboxError(
        failure,
        action === 'install' ? '无法安装更新，请重试。' : '无法打开官方下载页面。',
      )
    } finally {
      pending.value = null
    }
  }

  return {
    info,
    available,
    autoCheck,
    checked,
    pending,
    error,
    preferenceWarning,
    canCheck,
    canInstall,
    start,
    setAutoCheck,
    checkNow: () => checkForUpdate(false),
    install: () => perform('install'),
    openDownloads: () => perform('downloads'),
  }
}
