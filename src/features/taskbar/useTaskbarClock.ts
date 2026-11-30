import type { UnlistenFn } from '@tauri-apps/api/event'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { computed, nextTick, onMounted, onUnmounted, ref } from 'vue'
import { errorMessage } from '../../lib/command-error'
import { readPreference, writePreference } from '../../lib/preferences'

export type CompactMode = 'transparent' | 'cover'

interface TaskbarAppearance {
  dark: boolean
  accent: string | null
}

interface TaskbarClockOptions {
  desktop: boolean
  onNotice: (message: string) => void
  onExpand: () => void
  isControlFocused: (mode: CompactMode | null) => boolean
  focusControl: (mode: CompactMode | null) => void
}

const compactKey = 'pc-timer.compact'

export function useTaskbarClock({
  desktop,
  onNotice,
  onExpand,
  isControlFocused,
  focusControl,
}: TaskbarClockOptions) {
  const taskbarReady = ref(false)
  const taskbarAppearance = ref<TaskbarAppearance | null>(null)
  const compact = ref<CompactMode | null>(null)
  const compactBusy = ref(false)
  const compactNotice = ref('')
  const taskbarTheme = computed<'light' | 'dark'>(() =>
    taskbarAppearance.value?.dark === false ? 'light' : 'dark',
  )
  const taskbarAccent = computed(() => {
    const accent = taskbarAppearance.value?.accent
    return typeof accent === 'string' && /^#[\da-f]{6}$/i.test(accent) ? accent : undefined
  })

  let compactRequest = 0
  let mounted = false
  const taskbarListeners: UnlistenFn[] = []

  async function focusModeButton(mode: CompactMode | null) {
    await nextTick()
    if (mounted) {
      focusControl(compact.value ? null : (mode ?? 'transparent'))
    }
  }

  async function setCompact(mode: CompactMode | null) {
    if (!taskbarReady.value || compactBusy.value || compact.value === mode) {
      return
    }
    const previousMode = compact.value
    const keepFocus = isControlFocused(mode)
    const request = ++compactRequest
    compactBusy.value = true
    compactNotice.value = ''
    if (mode) {
      taskbarAppearance.value = null
    }
    try {
      const appearance = await invoke<TaskbarAppearance | null>('set_compact_mode', { mode })
      if (request !== compactRequest) {
        return
      }
      taskbarAppearance.value = mode ? (taskbarAppearance.value ?? appearance) : null
      compact.value = mode
      const message = writePreference(compactKey, mode ?? 'false') ? '' : '无法记住小钟模式。'
      onNotice(message)
      compactNotice.value = mode ? message : ''
      if (!mode) {
        onExpand()
      }
    } catch (error) {
      if (request === compactRequest) {
        if (mode) {
          onNotice(errorMessage(error, '无法显示小钟。请确认系统时钟可见后再试。'))
        } else {
          compactNotice.value = errorMessage(error, '无法展开设置，请再试一次。')
        }
      }
    } finally {
      if (request === compactRequest) {
        compactBusy.value = false
        if (keepFocus) {
          await focusModeButton(previousMode ?? mode)
        }
      }
    }
  }

  function onTaskbarUnavailable(payload: string) {
    const previousMode = compact.value
    const keepFocus = isControlFocused(null)
    compactRequest++
    compact.value = null
    compactBusy.value = false
    compactNotice.value = ''
    taskbarAppearance.value = null
    onNotice(errorMessage(payload, '找不到 Windows 任务栏上的系统时钟，已返回设置。'))
    writePreference(compactKey, 'false')
    onExpand()
    if (keepFocus) {
      void focusModeButton(previousMode)
    }
  }

  async function trackTaskbar<Payload>(event: string, handler: (payload: Payload) => void) {
    const unlisten = await listen<Payload>(event, ({ payload }) => {
      if (mounted) {
        handler(payload)
      }
    })
    if (mounted) {
      taskbarListeners.push(unlisten)
    } else {
      unlisten()
    }
  }

  function stopTaskbarTracking() {
    for (const unlisten of taskbarListeners.splice(0)) {
      unlisten()
    }
  }

  async function initializeTaskbar() {
    try {
      await trackTaskbar('taskbar-clock-unavailable', onTaskbarUnavailable)
      if (!mounted) {
        return
      }
      await trackTaskbar<TaskbarAppearance>('taskbar-appearance-changed', (appearance) => {
        if (compact.value || compactBusy.value) {
          taskbarAppearance.value = appearance
        }
      })
      if (!mounted) {
        return
      }
      taskbarReady.value = true
      const savedMode = readPreference(compactKey)
      if (savedMode === 'cover') {
        await setCompact(savedMode)
      } else if (savedMode === 'transparent' || savedMode === 'true') {
        await setCompact('transparent')
      }
    } catch {
      stopTaskbarTracking()
      if (mounted) {
        onNotice('暂时无法连接任务栏，请重启应用后再试。')
      }
    }
  }

  onMounted(() => {
    mounted = true
    if (desktop) {
      void initializeTaskbar()
    }
  })

  onUnmounted(() => {
    mounted = false
    compactRequest++
    stopTaskbarTracking()
  })

  return {
    compact,
    compactBusy,
    compactNotice,
    taskbarReady,
    taskbarTheme,
    taskbarAccent,
    setCompact,
  }
}
