import type { CaptureSnapshot } from '../toolbox/toolboxApi'
import type {
  CaptureMediaAction,
  CaptureMediaMode,
  CaptureMediaSession,
  LongshotSnapshot,
  RecordAction,
  RecordingFormat,
  RecordingOptions,
  RecordSnapshot,
  ScrollAxis,
} from './captureMedia'
import { computed, onUnmounted, ref, shallowRef } from 'vue'
import { toolboxError, toolboxRequest } from '../toolbox/toolboxApi'
import { defaultRecordingOptions, isRetryableLongshotBusy } from './captureMedia'

interface CaptureMediaOptions {
  capture: () => CaptureSnapshot | null
  acceptCapture: (value: CaptureSnapshot) => void
  syncCapture: () => Promise<void>
}

const longshotPollMs = 90
const longshotIdlePollMs = 150
const longshotMinPollDelayMs = 16
const longshotBusyBackoffMs = 150
const recordPollMs = 450

export function useCaptureMedia(options: CaptureMediaOptions) {
  const session = shallowRef<CaptureMediaSession | null>(null)
  const action = ref<CaptureMediaAction | null>(null)
  const axis = ref<ScrollAxis>('vertical')
  const error = ref('')
  const pollError = ref('')
  const notice = ref('')
  const mode = computed<CaptureMediaMode | null>(() => {
    if (session.value) return session.value.kind
    if (action.value === 'start-longshot') return 'longshot'
    if (action.value === 'prepare-recording') return 'recording'
    return null
  })

  let generation = 0
  let disposed = false
  let timer: ReturnType<typeof setTimeout> | undefined
  let inFlight: Promise<void> | undefined

  function clearPoll() {
    clearTimeout(timer)
    timer = undefined
  }

  function reset() {
    generation++
    clearPoll()
    inFlight = undefined
    session.value = null
    action.value = null
    error.value = ''
    pollError.value = ''
    notice.value = ''
  }

  function updateRecord(next: RecordSnapshot, previous: RecordSnapshot) {
    if (next.sessionId === previous.sessionId && next.revision >= previous.revision)
      session.value = { kind: 'recording', snapshot: next }
  }

  async function poll(current: CaptureMediaSession, isCurrent: () => boolean) {
    try {
      if (current.kind === 'longshot') {
        const { longshotId, revision } = current.snapshot
        const next = await toolboxRequest<LongshotSnapshot>('longshot_step', {
          longshotId,
          expectedRevision: revision,
        })
        if (isCurrent() && next.longshotId === longshotId && next.revision > revision)
          session.value = { kind: 'longshot', snapshot: next }
      } else {
        const next = await toolboxRequest<RecordSnapshot>('record_get', {
          sessionId: current.snapshot.sessionId,
        })
        if (isCurrent()) updateRecord(next, current.snapshot)
      }
    } catch (failure) {
      if (current.kind === 'longshot' && isRetryableLongshotBusy(failure)) return true
      if (isCurrent())
        pollError.value = toolboxError(
          failure,
          current.kind === 'longshot' ? '无法继续采样。' : '未能同步录屏状态。',
        )
    }
    return false
  }

  function schedulePoll(longshotDelayMs = longshotPollMs) {
    const current = session.value
    if (disposed || !current || action.value || pollError.value || inFlight || timer !== undefined)
      return
    if (
      current.kind === 'longshot'
        ? current.snapshot.match === 'limit'
        : !['recording', 'paused', 'finalizing'].includes(current.snapshot.state)
    )
      return

    const version = generation
    timer = setTimeout(
      () => {
        timer = undefined
        const isCurrent = () => generation === version
        const sampledAt = performance.now()
        inFlight = poll(current, isCurrent).then((busy) => {
          if (!isCurrent()) return
          inFlight = undefined
          if (current.kind === 'recording') schedulePoll()
          else {
            const latest = session.value
            const moved =
              latest?.kind === 'longshot' && latest.snapshot.revision > current.snapshot.revision
            const interval = moved ? longshotPollMs : longshotIdlePollMs
            const delay = busy
              ? longshotBusyBackoffMs
              : Math.max(
                  longshotMinPollDelayMs,
                  Math.ceil(sampledAt + interval - performance.now()),
                )
            schedulePoll(delay)
          }
        })
      },
      current.kind === 'longshot' ? longshotDelayMs : recordPollMs,
    )
  }

  async function run(
    nextAction: CaptureMediaAction,
    execute: (isCurrent: () => boolean) => Promise<void>,
    fallback: string,
  ) {
    if (disposed || action.value) return
    const version = generation
    const isCurrent = () => generation === version
    action.value = nextAction
    error.value = ''
    notice.value = ''
    clearPoll()
    try {
      if (inFlight) await inFlight
      if (isCurrent()) await execute(isCurrent)
    } catch (failure) {
      if (!isCurrent()) return
      if (nextAction === 'start-longshot' || nextAction === 'prepare-recording')
        await options.syncCapture().catch(() => undefined)
      if (isCurrent()) error.value = toolboxError(failure, fallback)
    } finally {
      if (isCurrent()) {
        action.value = null
        schedulePoll()
      }
    }
  }

  function startRequest(nextMode: CaptureMediaMode) {
    const current = options.capture()
    if (mode.value || action.value || !current?.selection) return
    const requiredState =
      nextMode === 'recording' && current.purpose === 'recording' ? 'selecting' : 'editing'
    if (current.state !== requiredState) return
    return { sessionId: current.sessionId, expectedRevision: current.revision }
  }

  function startLongshot(direction: ScrollAxis) {
    const request = startRequest('longshot')
    if (!request) return
    axis.value = direction
    return run(
      'start-longshot',
      async (isCurrent) => {
        const next = await toolboxRequest<LongshotSnapshot>('longshot_begin', {
          ...request,
          axis: direction,
        })
        if (isCurrent()) session.value = { kind: 'longshot', snapshot: next }
      },
      '无法开始长截图。',
    )
  }

  function prepareRecording() {
    const request = startRequest('recording')
    if (!request) return
    return run(
      'prepare-recording',
      async (isCurrent) => {
        const next = await toolboxRequest<RecordSnapshot>('record_prepare', request)
        if (isCurrent()) session.value = { kind: 'recording', snapshot: next }
      },
      '无法准备录屏选区。',
    )
  }

  function startRecording({
    fps,
    showCursor,
    showClicks,
  }: RecordingOptions = defaultRecordingOptions) {
    const current = session.value
    if (current?.kind !== 'recording' || current.snapshot.state !== 'prepared') return
    return run(
      'start-recording',
      async (isCurrent) => {
        const next = await toolboxRequest<RecordSnapshot>('record_start', {
          sessionId: current.snapshot.sessionId,
          fps,
          showCursor,
          showClicks,
        })
        if (isCurrent()) updateRecord(next, current.snapshot)
      },
      '无法开始录制。',
    )
  }

  function returnToEditor() {
    if (action.value === 'start-recording') {
      generation++
      action.value = null
    }
    return run(
      'return',
      async (isCurrent) => {
        const current = session.value
        if (!current) return
        if (current.kind === 'longshot') {
          const next = await toolboxRequest<CaptureSnapshot>('longshot_cancel', {
            longshotId: current.snapshot.longshotId,
          })
          if (!isCurrent()) return
          options.acceptCapture(next)
        } else {
          await toolboxRequest<RecordSnapshot>('record_control', {
            sessionId: current.snapshot.sessionId,
            action: 'cancel',
          })
          if (!isCurrent()) return
          try {
            await options.syncCapture()
          } finally {
            if (isCurrent()) session.value = null
          }
        }
        if (isCurrent()) reset()
      },
      '无法返回截图编辑。',
    )
  }

  function returnOnEscape() {
    const current = session.value
    if (current?.kind === 'longshot' || current?.snapshot.state === 'prepared')
      return returnToEditor()
  }

  function finishLongshot() {
    return run(
      'finish',
      async (isCurrent) => {
        let current = session.value
        if (current?.kind !== 'longshot') return
        if (!pollError.value && current.snapshot.match !== 'limit') {
          await poll(current, isCurrent)
          if (!isCurrent()) return
          current = session.value
          if (current?.kind !== 'longshot') return
        }
        const next = await toolboxRequest<CaptureSnapshot>('longshot_finish', {
          longshotId: current.snapshot.longshotId,
          expectedRevision: current.snapshot.revision,
        })
        if (!isCurrent()) return
        options.acceptCapture(next)
        if (isCurrent()) reset()
      },
      '无法完成长截图。',
    )
  }

  function recordControl(command: RecordAction) {
    return run(
      command,
      async (isCurrent) => {
        const current = session.value
        if (current?.kind !== 'recording') return
        const { state, sessionId } = current.snapshot
        if (state !== 'recording' && state !== 'paused') return
        const next = await toolboxRequest<RecordSnapshot>('record_control', {
          sessionId,
          action: command,
        })
        if (isCurrent()) {
          updateRecord(next, current.snapshot)
          pollError.value = ''
        }
      },
      '无法操作当前录屏。',
    )
  }

  function exportRecording(format: RecordingFormat) {
    const current = session.value
    if (current?.kind !== 'recording') return
    const { recordingId, state } = current.snapshot
    if (!recordingId || (state !== 'ready' && state !== 'saved')) return
    const formatName = format.toUpperCase()
    return run(
      `export-${format}`,
      async (isCurrent) => {
        const next = await toolboxRequest<{ saved: boolean }>('record_export', {
          recordingId,
          format,
        })
        if (!isCurrent()) return
        if (next.saved)
          session.value = { kind: 'recording', snapshot: { ...current.snapshot, state: 'saved' } }
        notice.value = next.saved ? `${formatName} 已保存。` : '已取消保存，可以重新保存。'
      },
      `无法保存 ${formatName}。`,
    )
  }

  function retry() {
    pollError.value = ''
    schedulePoll()
  }

  onUnmounted(() => {
    disposed = true
    reset()
  })

  return {
    mode,
    session,
    axis,
    action,
    error,
    pollError,
    notice,
    startLongshot,
    prepareRecording,
    startRecording,
    finishLongshot,
    recordControl,
    exportRecording,
    returnToEditor,
    returnOnEscape,
    retry,
    reset,
  }
}
