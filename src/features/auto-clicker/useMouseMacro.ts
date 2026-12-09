import type { UnlistenFn } from '@tauri-apps/api/event'
import type { CommandError } from '../toolbox/toolboxApi'
import { computed, onMounted, onUnmounted, ref, shallowRef } from 'vue'
import { toolboxError, toolboxListen, toolboxRequest } from '../toolbox/toolboxApi'

type MouseMacroPhase = 'idle' | 'armingRecord' | 'recording' | 'armingPlay' | 'playing' | 'stopping'

export interface MouseMacroSnapshot {
  revision: number
  phase: MouseMacroPhase
  recording: { eventCount: number; durationMs: number } | null
  playback: { iteration: number; repeats: number } | null
  notice: string | null
  error: CommandError | null
}

const stateEvent = 'mouse-macro-changed'
export const maximumRepeats = 100
export const preparationSeconds = 3

function parseRepeats(value: string) {
  const text = value.trim()
  const count = Number(text)
  return /^\d+$/.test(text) && count >= 1 && count <= maximumRepeats ? count : null
}

export function useMouseMacro(desktop: boolean) {
  const snapshot = shallowRef<MouseMacroSnapshot | null>(null)
  const repeatInput = ref('1')
  const connecting = ref(false)
  const connectionError = ref('')
  const actionError = ref('')
  const starting = ref<'record' | 'play' | null>(null)
  const requestingStop = ref(false)
  const secondsRemaining = ref(0)

  const ready = computed(() => snapshot.value !== null)
  const phase = computed(() => snapshot.value?.phase ?? 'idle')
  const recording = computed(() => snapshot.value?.recording ?? null)
  const playback = computed(() => snapshot.value?.playback ?? null)
  const notice = computed(() => snapshot.value?.notice ?? '')
  const error = computed(
    () => connectionError.value || actionError.value || snapshot.value?.error?.message || '',
  )
  const repeats = computed(() => parseRepeats(repeatInput.value))
  const active = computed(() => phase.value !== 'idle')
  const stopping = computed(() => phase.value === 'stopping' || requestingStop.value)
  const canRecord = computed(
    () => ready.value && !active.value && !starting.value && !stopping.value,
  )
  const canPlay = computed(
    () => canRecord.value && recording.value !== null && repeats.value !== null,
  )
  const canStop = computed(() => active.value && !stopping.value)

  let mounted = false
  let detach: UnlistenFn | undefined
  let countdownTimer: ReturnType<typeof setInterval> | undefined
  let latestOperation = 0

  function updateCountdown(next: MouseMacroPhase) {
    clearInterval(countdownTimer)
    countdownTimer = undefined
    secondsRemaining.value = 0
    if (next === 'armingRecord' || next === 'armingPlay') {
      const endsAt = performance.now() + preparationSeconds * 1000
      secondsRemaining.value = preparationSeconds
      countdownTimer = setInterval(() => {
        secondsRemaining.value = Math.max(0, Math.ceil((endsAt - performance.now()) / 1000))
        if (secondsRemaining.value === 0) clearInterval(countdownTimer)
      }, 200)
    }
  }

  function accept(next: MouseMacroSnapshot) {
    if (!mounted || (snapshot.value && next.revision <= snapshot.value.revision)) return
    if (next.phase !== phase.value) {
      updateCountdown(next.phase)
      actionError.value = ''
    }
    snapshot.value = next
    connectionError.value = ''
  }

  async function connect() {
    if (!desktop || !mounted || connecting.value) return
    connecting.value = true
    connectionError.value = ''
    try {
      if (!detach) {
        const unlisten = await toolboxListen<MouseMacroSnapshot>(stateEvent, accept)
        if (!mounted) {
          unlisten()
          return
        }
        detach = unlisten
      }
      accept(await toolboxRequest<MouseMacroSnapshot>('mouse_macro_get'))
    } catch (failure) {
      if (mounted && !ready.value) {
        connectionError.value = toolboxError(failure, '无法读取鼠标录制状态，请重试。')
      }
    } finally {
      if (mounted) connecting.value = false
    }
  }

  async function request(
    command: 'mouse_macro_record' | 'mouse_macro_play' | 'mouse_macro_stop',
    fallback: string,
    input?: { repeats: number },
  ) {
    const operation = ++latestOperation
    actionError.value = ''
    try {
      accept(await toolboxRequest<MouseMacroSnapshot>(command, input))
    } catch (failure) {
      if (
        mounted &&
        operation === latestOperation &&
        (command !== 'mouse_macro_stop' || active.value)
      ) {
        actionError.value = toolboxError(failure, fallback)
      }
    }
  }

  async function record() {
    if (!mounted || !canRecord.value) return
    starting.value = 'record'
    try {
      await request('mouse_macro_record', '无法开始录制，请重试。')
    } finally {
      starting.value = null
    }
  }

  async function play() {
    const count = repeats.value
    if (!mounted || !canPlay.value || count === null) return
    starting.value = 'play'
    try {
      await request('mouse_macro_play', '无法开始播放，请重试。', { repeats: count })
    } finally {
      starting.value = null
    }
  }

  async function stop() {
    if (!mounted || !canStop.value) return
    requestingStop.value = true
    try {
      await request('mouse_macro_stop', '无法停止。请按 Esc 再试。')
    } finally {
      requestingStop.value = false
    }
  }

  onMounted(() => {
    mounted = true
    void connect()
  })

  onUnmounted(() => {
    mounted = false
    detach?.()
    clearInterval(countdownTimer)
  })

  return {
    ready,
    connecting,
    connectionError,
    error,
    phase,
    recording,
    playback,
    notice,
    repeatInput,
    repeats,
    secondsRemaining,
    starting,
    active,
    stopping,
    canRecord,
    canPlay,
    canStop,
    connect,
    record,
    play,
    stop,
  }
}
