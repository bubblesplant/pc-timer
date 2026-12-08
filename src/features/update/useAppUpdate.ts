import { Channel, invoke } from '@tauri-apps/api/core'
import { computed, ref, shallowRef } from 'vue'
import { readPreference, writePreference } from '../../lib/preferences'
import { toolboxError } from '../toolbox/toolboxApi'
import { useDownloadSpeed } from './useDownloadSpeed'

interface UpdateInfo {
  version: string
  mode: 'installed' | 'portable' | 'unavailable'
}

interface AvailableUpdate {
  version: string
  notes: string | null
}

interface UpdateCheckResult {
  revision: number
  available: AvailableUpdate | null
}

export type UpdateProgressEvent =
  | { phase: 'downloading'; downloadedBytes: number; totalBytes: number | null }
  | { phase: 'verifying' }
  | { phase: 'installing' }

const autoCheckKey = 'pc-timer:auto-check-updates'

export type UpdateController = ReturnType<typeof useAppUpdate>

export function useAppUpdate(desktop: boolean) {
  const info = shallowRef<UpdateInfo | null>(null)
  const available = shallowRef<AvailableUpdate | null>(null)
  const autoCheck = ref(desktop && readPreference(autoCheckKey) !== 'false')
  const schedulingAutoCheck = ref(false)
  const checked = ref(false)
  const pending = ref<'info' | 'check' | 'install' | 'downloads' | null>(null)
  const installProgress = shallowRef<UpdateProgressEvent | null>(null)
  const downloadSpeed = useDownloadSpeed()
  const downloadPercent = computed(() => {
    const progress = installProgress.value
    if (progress?.phase !== 'downloading' || progress.totalBytes === null) return undefined
    const { downloadedBytes, totalBytes } = progress
    if (totalBytes <= 0 || downloadedBytes > totalBytes) return undefined
    if (downloadedBytes === totalBytes) return 100
    return Math.min(99, Math.floor((downloadedBytes / totalBytes) * 100))
  })
  const checkError = ref('')
  const actionError = ref('')
  const error = computed(() => actionError.value || checkError.value)
  const preferenceWarning = ref('')
  const canCheck = computed(
    () => desktop && info.value !== null && info.value.mode !== 'unavailable',
  )
  const canInstall = computed(() => info.value?.mode === 'installed' && available.value !== null)

  let started = false
  let checkRevision = 0

  function acceptCheck(result: UpdateCheckResult) {
    if (result.revision <= checkRevision) return
    checkRevision = result.revision
    available.value = result.available
    checked.value = true
    checkError.value = ''
  }

  async function configureSchedule(enabled: boolean) {
    schedulingAutoCheck.value = true
    preferenceWarning.value = ''
    try {
      const updates = enabled ? new Channel<UpdateCheckResult>(acceptCheck) : null
      await invoke('update_schedule', { updates })
      return true
    } catch (failure) {
      preferenceWarning.value = toolboxError(failure, '无法设置自动检查更新，请重试。')
      return false
    } finally {
      schedulingAutoCheck.value = false
    }
  }

  async function checkForUpdate(startup: boolean) {
    if (!desktop || pending.value || info.value?.mode === 'unavailable') return
    pending.value = info.value ? 'check' : 'info'
    checkError.value = ''
    actionError.value = ''
    try {
      const firstRead = !info.value
      info.value ??= await invoke<UpdateInfo>('update_info')
      if (info.value.mode === 'unavailable') return
      if (firstRead) await configureSchedule(autoCheck.value)
      if (startup && !autoCheck.value) return
      pending.value = 'check'
      acceptCheck(await invoke<UpdateCheckResult>('update_check'))
    } catch (failure) {
      checkError.value = toolboxError(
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

  async function setAutoCheck(enabled: boolean) {
    if (!canCheck.value || schedulingAutoCheck.value || enabled === autoCheck.value) return
    const previous = autoCheck.value
    autoCheck.value = enabled
    if (!(await configureSchedule(enabled))) {
      autoCheck.value = previous
      return
    }
    preferenceWarning.value = writePreference(autoCheckKey, String(enabled))
      ? ''
      : '无法保存自动检查设置，本次运行仍会保留你的选择。'
  }

  async function perform(action: 'install' | 'downloads') {
    if (!desktop || pending.value || (action === 'install' && !canInstall.value)) return
    pending.value = action
    checkError.value = ''
    actionError.value = ''
    let settled = false
    try {
      if (action === 'install') {
        const progress = new Channel<UpdateProgressEvent>((event) => {
          if (settled) return
          installProgress.value = event
          if (event.phase === 'downloading') {
            downloadSpeed.record(event.downloadedBytes)
          } else {
            downloadSpeed.reset()
          }
        })
        await invoke('update_install', { progress })
      } else {
        await invoke('update_download_page')
      }
    } catch (failure) {
      actionError.value = toolboxError(
        failure,
        action === 'install' ? '无法安装更新，请重试。' : '无法打开官方下载页面。',
      )
    } finally {
      settled = true
      downloadSpeed.reset()
      installProgress.value = null
      pending.value = null
    }
  }

  return {
    info,
    available,
    autoCheck,
    schedulingAutoCheck,
    checked,
    pending,
    installProgress,
    downloadBytesPerSecond: downloadSpeed.bytesPerSecond,
    downloadPercent,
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
