import type { UnlistenFn } from '@tauri-apps/api/event'
import type { AutoClickerState } from './autoClickerSettings'
import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { computed, onMounted, onUnmounted, ref, shallowRef } from 'vue'
import { errorMessage } from '../../lib/command-error'
import { defaultSettings, makeDraft, parseDraft, sameSettings } from './autoClickerSettings'

const stateEvent = 'auto-clicker-state-changed'

export function useAutoClicker(desktop: boolean) {
  const state = shallowRef<AutoClickerState | null>(null)
  const draft = ref(makeDraft(defaultSettings))
  const connected = ref(false)
  const connecting = ref(false)
  const connectionError = ref('')
  const actionError = ref('')
  const pending = ref<'save' | 'start' | null>(null)
  const stopping = ref(false)

  const settings = computed(() => state.value?.settings ?? defaultSettings)
  const ready = computed(() => connected.value && state.value !== null)
  const running = computed(() => state.value?.running ?? false)
  const shortcutRegistered = computed(() => state.value?.shortcutRegistered ?? false)
  const parsedDraft = computed(() => parseDraft(draft.value))
  const dirty = computed(() => !sameSettings(settings.value, parsedDraft.value))
  const canEdit = computed(() => ready.value && !running.value && !pending.value && !stopping.value)
  const canStart = computed(() => canEdit.value && !dirty.value && shortcutRegistered.value)
  const canSave = computed(
    () =>
      canEdit.value &&
      parsedDraft.value !== null &&
      (dirty.value || !shortcutRegistered.value || Boolean(state.value?.error)),
  )
  const canStop = computed(() => ready.value && running.value && !stopping.value)
  const error = computed(
    () =>
      connectionError.value ||
      actionError.value ||
      state.value?.error ||
      (ready.value && !shortcutRegistered.value ? '快捷键未生效，请更换或重新保存。' : ''),
  )

  let mounted = false
  let unlisten: UnlistenFn | undefined

  function accept(next: AutoClickerState) {
    const previous = state.value
    if (!mounted || (previous && next.revision <= previous.revision)) {
      return
    }
    if (!previous || sameSettings(previous.settings, parsedDraft.value)) {
      draft.value = makeDraft(next.settings)
    } else if (previous.settings.shortcut !== next.settings.shortcut) {
      const binding = makeDraft(next.settings)
      draft.value = { ...draft.value, modifiers: binding.modifiers, key: binding.key }
    }
    connectionError.value = ''
    state.value = next
  }

  async function connect() {
    if (!desktop || !mounted || connecting.value) {
      return
    }
    connecting.value = true
    try {
      if (!unlisten) {
        const detach = await listen<AutoClickerState>(
          stateEvent,
          ({ payload }) => accept(payload),
          {
            target: 'main',
          },
        )
        if (!mounted) {
          detach()
          return
        }
        unlisten = detach
        connected.value = true
      }
      accept(await invoke<AutoClickerState>('get_auto_clicker_state'))
    } catch (failure) {
      if (mounted && !ready.value) {
        connectionError.value = errorMessage(failure, '无法读取鼠标连点状态，请重试。')
      }
    } finally {
      if (mounted) {
        connecting.value = false
      }
    }
  }

  async function save() {
    const proposed = parsedDraft.value
    if (!mounted || !proposed || !canSave.value) {
      return
    }
    pending.value = 'save'
    actionError.value = ''
    try {
      accept(await invoke<AutoClickerState>('configure_auto_clicker', { settings: proposed }))
    } catch (failure) {
      if (mounted) {
        actionError.value = errorMessage(failure, '无法保存连点设置，请重试。')
      }
    } finally {
      if (mounted) {
        pending.value = null
      }
    }
  }

  async function start() {
    if (!mounted || !canStart.value) {
      return
    }
    pending.value = 'start'
    actionError.value = ''
    try {
      accept(await invoke<AutoClickerState>('set_auto_clicker_running', { running: true }))
    } catch (failure) {
      if (mounted) {
        actionError.value = errorMessage(failure, '无法开始连点，请重试。')
      }
    } finally {
      if (mounted) {
        pending.value = null
      }
    }
  }

  async function stop() {
    if (!mounted || !canStop.value) {
      return
    }
    stopping.value = true
    actionError.value = ''
    try {
      accept(await invoke<AutoClickerState>('set_auto_clicker_running', { running: false }))
    } catch (failure) {
      if (mounted && running.value) {
        actionError.value = errorMessage(failure, '无法停止连点，请试用全局快捷键。')
      }
    } finally {
      if (mounted) {
        stopping.value = false
      }
    }
  }

  onMounted(() => {
    mounted = true
    void connect()
  })

  onUnmounted(() => {
    mounted = false
    unlisten?.()
  })

  return {
    draft,
    settings,
    ready,
    running,
    dirty,
    shortcutRegistered,
    connecting,
    connectionError,
    error,
    pending,
    stopping,
    canEdit,
    canStart,
    canSave,
    canStop,
    connect,
    save,
    start,
    stop,
  }
}
