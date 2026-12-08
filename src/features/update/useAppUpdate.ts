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
  ready: boolean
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
const autoDownloadKey = 'pc-timer:auto-download-updates'

export type UpdateController = ReturnType<typeof useAppUpdate>

export function useAppUpdate(desktop: boolean) {
  const info = shallowRef<UpdateInfo | null>(null)
  const available = shallowRef<AvailableUpdate | null>(null)
  const autoCheck = ref(desktop && readPreference(autoCheckKey) !== 'false')
  const autoDownload = ref(desktop && readPreference(autoDownloadKey) === 'true')
  const schedulingAutoCheck = ref(false)
  const checked = ref(false)
  const pending = ref<'info' | 'check' | 'install' | 'downloads' | null>(null)
  const installing = ref(false)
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
  const canAutoDownload = computed(() => info.value?.mode === 'installed')
  const canInstall = computed(() => canAutoDownload.value && available.value !== null)
  const ready = computed(() => available.value?.ready === true)

  let started = false
  let checkRevision = 0
  let downloadAttemptRevision = 0

  function acceptCheck(result: UpdateCheckResult) {
    if (result.revision <= checkRevision) return
    checkRevision = result.revision
    if (available.value?.version !== result.available?.version) actionError.value = ''
    available.value = result.available
    checked.value = true
    checkError.value = ''
  }

  function maybeDownloadUpdate() {
    if (autoDownload.value && checkRevision > downloadAttemptRevision) {
      void transfer('download')
    }
  }

  async function configureSchedule(enabled: boolean) {
    schedulingAutoCheck.value = true
    preferenceWarning.value = ''
    try {
      const updates = enabled
        ? new Channel<UpdateCheckResult>((result) => {
            if (!autoCheck.value) return
            acceptCheck(result)
            maybeDownloadUpdate()
          })
        : null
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
      maybeDownloadUpdate()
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

  function setAutoDownload(enabled: boolean) {
    if (!canAutoDownload.value || enabled === autoDownload.value) return
    autoDownload.value = enabled
    preferenceWarning.value = writePreference(autoDownloadKey, String(enabled))
      ? ''
      : '无法保存自动下载设置，本次运行仍会保留你的选择。'
    if (enabled) {
      if (pending.value !== 'install') downloadAttemptRevision = 0
      maybeDownloadUpdate()
    }
  }

  async function transfer(action: 'download' | 'install') {
    const offer = available.value
    const wantsInstall = action === 'install'
    if (!canAutoDownload.value || pending.value || !offer || offer.ready !== wantsInstall) return
    if (!wantsInstall) downloadAttemptRevision = checkRevision
    pending.value = 'install'
    installing.value = wantsInstall
    checkError.value = ''
    actionError.value = ''
    let settled = false
    try {
      const progress = new Channel<UpdateProgressEvent>((event) => {
        if (settled) return
        installProgress.value = event
        if (event.phase === 'downloading') {
          downloadSpeed.record(event.downloadedBytes)
        } else {
          downloadSpeed.reset()
        }
      })
      const args = { version: offer.version, progress }
      if (wantsInstall) {
        await invoke('update_install', args)
      } else {
        acceptCheck(await invoke<UpdateCheckResult>('update_download', args))
      }
    } catch (failure) {
      actionError.value = toolboxError(
        failure,
        wantsInstall ? '无法安装更新，请重试。' : '无法下载更新，请检查网络后重试。',
      )
    } finally {
      settled = true
      downloadSpeed.reset()
      installProgress.value = null
      installing.value = false
      pending.value = null
      maybeDownloadUpdate()
    }
  }

  async function openDownloads() {
    if (!desktop || pending.value) return
    pending.value = 'downloads'
    checkError.value = ''
    actionError.value = ''
    try {
      await invoke('update_download_page')
    } catch (failure) {
      actionError.value = toolboxError(failure, '无法打开官方下载页面。')
    } finally {
      pending.value = null
      maybeDownloadUpdate()
    }
  }

  return {
    info,
    available,
    autoCheck,
    autoDownload,
    schedulingAutoCheck,
    checked,
    pending,
    installing,
    installProgress,
    downloadBytesPerSecond: downloadSpeed.bytesPerSecond,
    downloadPercent,
    actionError,
    error,
    preferenceWarning,
    canCheck,
    canAutoDownload,
    canInstall,
    ready,
    start,
    setAutoCheck,
    setAutoDownload,
    checkNow: () => checkForUpdate(false),
    download: () => transfer('download'),
    install: () => transfer('install'),
    openDownloads,
  }
}
