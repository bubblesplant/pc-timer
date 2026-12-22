import type { CaptureSnapshot } from '../toolbox/toolboxApi'
import type { LongshotSnapshot, RecordSnapshot } from './captureMedia'
import { afterEach, beforeEach, expect, it, vi } from 'vite-plus/test'
import { toolboxRequest } from '../toolbox/toolboxApi'
import { useCaptureMedia } from './useCaptureMedia'

vi.mock('vue', async (importOriginal) => ({
  ...(await importOriginal<typeof import('vue')>()),
  onUnmounted: vi.fn(),
}))

vi.mock('../toolbox/toolboxApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../toolbox/toolboxApi')>()),
  toolboxRequest: vi.fn(),
}))

const request = vi.mocked(toolboxRequest)

const capture: CaptureSnapshot = {
  sessionId: 'capture-session',
  revision: 3,
  state: 'editing',
  purpose: 'screenshot',
  topologyEpoch: 1,
  monitors: [],
  snapWindows: [],
  selection: { x: 24, y: 30, width: 420, height: 320 },
  editorMonitorId: 'monitor-0',
  editorBoundsPx: null,
  image: { assetId: 'original', revision: 1, widthPx: 420, heightPx: 320 },
  error: null,
}

function longshot(overrides: Partial<LongshotSnapshot> = {}): LongshotSnapshot {
  return {
    longshotId: 'longshot-session',
    revision: 1,
    sections: 1,
    widthPx: 420,
    heightPx: 320,
    viewportOffsetPx: 0,
    match: 'initial',
    ...overrides,
  }
}

function record(overrides: Partial<RecordSnapshot> = {}): RecordSnapshot {
  return {
    sessionId: 'record-session',
    revision: 1,
    state: 'recording',
    elapsedMs: 0,
    recordingId: null,
    error: null,
    ...overrides,
  }
}

function setup(current = capture) {
  const acceptCapture = vi.fn()
  const syncCapture = vi.fn(async () => {})
  return {
    media: useCaptureMedia({ capture: () => current, acceptCapture, syncCapture }),
    acceptCapture,
    syncCapture,
  }
}

beforeEach(() => {
  vi.useFakeTimers()
  request.mockReset()
})

afterEach(() => {
  vi.clearAllTimers()
  vi.useRealTimers()
})

it('starts sampling at 90 ms without overlapping requests and waits before finishing', async () => {
  const { media, acceptCapture } = setup()
  let resolveSample!: (snapshot: LongshotSnapshot) => void
  const stitched: CaptureSnapshot = {
    ...capture,
    revision: 4,
    image: { assetId: 'stitched', revision: 1, widthPx: 420, heightPx: 850 },
  }
  request
    .mockResolvedValueOnce(longshot())
    .mockReturnValueOnce(new Promise((resolve) => (resolveSample = resolve)))
    .mockResolvedValueOnce(longshot({ revision: 3, sections: 3, heightPx: 850, match: 'added' }))
    .mockResolvedValueOnce(stitched)

  await media.startLongshot('vertical')
  await vi.advanceTimersByTimeAsync(89)
  expect(request).toHaveBeenCalledTimes(1)
  await vi.advanceTimersByTimeAsync(1)
  expect(request).toHaveBeenCalledTimes(2)
  await vi.advanceTimersByTimeAsync(1_500)
  const finishing = media.finishLongshot()
  expect(request.mock.calls).toEqual([
    ['longshot_begin', { sessionId: 'capture-session', expectedRevision: 3, axis: 'vertical' }],
    ['longshot_step', { longshotId: 'longshot-session', expectedRevision: 1 }],
  ])
  resolveSample(longshot({ revision: 2, sections: 2, heightPx: 560, match: 'added' }))
  await finishing

  expect(request.mock.calls.slice(2)).toEqual([
    ['longshot_step', { longshotId: 'longshot-session', expectedRevision: 2 }],
    ['longshot_finish', { longshotId: 'longshot-session', expectedRevision: 3 }],
  ])
  expect(acceptCapture).toHaveBeenCalledWith(stitched)
  expect(media.mode.value).toBeNull()
  await vi.advanceTimersByTimeAsync(1_500)
  expect(request).toHaveBeenCalledTimes(4)
})

it('keeps overlapping frames while a scrolling page moves during a slow sample response', async () => {
  const { media } = setup()
  const initial = longshot()
  const maxShiftPx = initial.heightPx - initial.heightPx / 5
  const startedAt = performance.now()
  const samples: { offset: number; expectedRevision: unknown }[] = []
  let frontier = 0
  let snapshot = initial
  request.mockResolvedValueOnce(initial).mockImplementation(async (command, body) => {
    expect(command).toBe('longshot_step')
    const offset = Math.floor(performance.now() - startedAt)
    samples.push({ offset, expectedRevision: body?.expectedRevision })
    await new Promise<void>((resolve) => setTimeout(resolve, 120))
    if (offset - frontier > maxShiftPx) {
      snapshot = {
        ...snapshot,
        revision: snapshot.revision + 1,
        viewportOffsetPx: null,
        match: 'unmatched',
      }
    } else {
      frontier = offset
      snapshot = longshot({
        revision: snapshot.revision + 1,
        sections: snapshot.sections + 1,
        heightPx: initial.heightPx + offset,
        viewportOffsetPx: offset,
        match: 'added',
      })
    }
    return snapshot
  })

  await media.startLongshot('vertical')
  await vi.advanceTimersByTimeAsync(482)

  expect(media.session.value?.snapshot).toMatchObject({
    match: 'added',
    sections: 4,
    heightPx: 682,
    viewportOffsetPx: 362,
  })
  expect(samples).toEqual([
    { offset: 90, expectedRevision: 1 },
    { offset: 226, expectedRevision: 2 },
    { offset: 362, expectedRevision: 3 },
  ])
})

it('polls at 150 ms without committing the same revision when the page stops moving', async () => {
  const { media } = setup()
  const initial = longshot()
  request.mockResolvedValueOnce(initial).mockResolvedValue({ ...initial })
  await media.startLongshot('vertical')

  const existing = media.session.value
  await vi.advanceTimersByTimeAsync(90)
  expect(request).toHaveBeenCalledTimes(2)
  expect(media.session.value).toBe(existing)

  await vi.advanceTimersByTimeAsync(149)
  expect(request).toHaveBeenCalledTimes(2)
  await vi.advanceTimersByTimeAsync(1)
  expect(request).toHaveBeenCalledTimes(3)
  expect(media.session.value).toBe(existing)
})

it('skips missed sampling deadlines and stops the next sample when returning to editing', async () => {
  const { media, acceptCapture } = setup()
  let resolveSample!: (snapshot: LongshotSnapshot) => void
  request
    .mockResolvedValueOnce(longshot())
    .mockReturnValueOnce(new Promise((resolve) => (resolveSample = resolve)))
    .mockResolvedValueOnce(longshot({ revision: 3, sections: 3, match: 'added' }))
    .mockResolvedValueOnce(capture)

  await media.startLongshot('vertical')
  await vi.advanceTimersByTimeAsync(600)
  expect(request).toHaveBeenCalledTimes(2)
  resolveSample(longshot({ revision: 2, sections: 2, match: 'added' }))

  await vi.advanceTimersByTimeAsync(15)
  expect(request).toHaveBeenCalledTimes(2)
  await vi.advanceTimersByTimeAsync(1)
  expect(request).toHaveBeenCalledTimes(3)
  expect(request).toHaveBeenLastCalledWith('longshot_step', {
    longshotId: 'longshot-session',
    expectedRevision: 2,
  })

  await media.returnToEditor()
  await vi.advanceTimersByTimeAsync(1_500)
  expect(request).toHaveBeenCalledTimes(4)
  expect(request).toHaveBeenLastCalledWith('longshot_cancel', { longshotId: 'longshot-session' })
  expect(acceptCapture).toHaveBeenCalledWith(capture)
})

it('retains the partial longshot at the limit and never requests more frames until it returns', async () => {
  const { media, acceptCapture } = setup()
  const limit = longshot({ revision: 2, sections: 8, widthPx: 3_400, match: 'limit' })
  request
    .mockResolvedValueOnce(longshot())
    .mockResolvedValueOnce(limit)
    .mockResolvedValueOnce(capture)
  await media.startLongshot('horizontal')
  await vi.advanceTimersByTimeAsync(1_500)
  expect(request).toHaveBeenCalledTimes(2)
  expect(media.session.value).toEqual({ kind: 'longshot', snapshot: limit })
  await media.returnToEditor()

  expect(request).toHaveBeenLastCalledWith('longshot_cancel', { longshotId: 'longshot-session' })
  expect(acceptCapture).toHaveBeenCalledWith(capture)
  expect(media.mode.value).toBeNull()
})

it('backs off after a busy response and resamples with the same revision', async () => {
  const { media } = setup()
  const added = longshot({ revision: 2, sections: 2, match: 'added' })
  const busy = Object.assign(new Error('正在生成预览。'), { code: 'BUSY', retryable: true })
  request
    .mockResolvedValueOnce(longshot())
    .mockImplementationOnce(
      () =>
        new Promise((_, reject) => {
          setTimeout(reject, 120, busy)
        }),
    )
    .mockResolvedValueOnce(added)
  await media.startLongshot('vertical')
  await vi.advanceTimersByTimeAsync(359)
  expect(request).toHaveBeenCalledTimes(2)
  expect(media.pollError.value).toBe('')
  await vi.advanceTimersByTimeAsync(1)
  expect(request.mock.calls.slice(1)).toEqual([
    ['longshot_step', { longshotId: 'longshot-session', expectedRevision: 1 }],
    ['longshot_step', { longshotId: 'longshot-session', expectedRevision: 1 }],
  ])
  expect(media.pollError.value).toBe('')
  expect(media.session.value).toEqual({ kind: 'longshot', snapshot: added })
})

it('prepares without starting or polling and returns with Escape before recording', async () => {
  const { media, syncCapture } = setup()
  const prepared = record({ state: 'prepared' })
  request
    .mockResolvedValueOnce(prepared)
    .mockResolvedValueOnce(record({ revision: 2, state: 'cancelled' }))

  await media.startRecording()
  expect(request).not.toHaveBeenCalled()
  const preparing = media.prepareRecording()
  expect(media.mode.value).toBe('recording')
  expect(media.action.value).toBe('prepare-recording')
  await preparing
  expect(media.session.value).toEqual({ kind: 'recording', snapshot: prepared })
  await vi.advanceTimersByTimeAsync(1_500)
  expect(request.mock.calls).toEqual([
    ['record_prepare', { sessionId: 'capture-session', expectedRevision: 3 }],
  ])

  await media.returnOnEscape()
  expect(request).toHaveBeenLastCalledWith('record_control', {
    sessionId: 'record-session',
    action: 'cancel',
  })
  expect(syncCapture).toHaveBeenCalledOnce()
  expect(media.mode.value).toBeNull()
})

it('leaves the selection editor available when preparing the recording fails', async () => {
  const { media, syncCapture } = setup()
  request.mockRejectedValueOnce({ message: '录屏选区已失效。' })

  await media.prepareRecording()

  expect(syncCapture).toHaveBeenCalledOnce()
  expect(media.mode.value).toBeNull()
  expect(media.error.value).toBe('录屏选区已失效。')
})

it('prepares a direct recording from the selected rectangle without a screenshot image', async () => {
  const { media } = setup({ ...capture, purpose: 'recording', state: 'selecting', image: null })
  request.mockResolvedValueOnce(record({ state: 'prepared' }))

  await media.startLongshot('vertical')
  expect(request).not.toHaveBeenCalled()
  await media.prepareRecording()

  expect(request.mock.calls).toEqual([
    ['record_prepare', { sessionId: 'capture-session', expectedRevision: 3 }],
  ])
  expect(media.session.value?.snapshot).toEqual(record({ state: 'prepared' }))
})

it('does not prepare recording before selecting an area or from uncommitted screenshot selections', async () => {
  await setup({
    ...capture,
    purpose: 'recording',
    state: 'selecting',
    selection: null,
    image: null,
  }).media.prepareRecording()
  await setup({ ...capture, state: 'selecting', image: null }).media.prepareRecording()

  expect(request).not.toHaveBeenCalled()
})

it('retains a prepared selection after a startup failure and only shows recording after success', async () => {
  const { media, syncCapture } = setup()
  const prepared = record({ state: 'prepared' })
  const recording = record({ revision: 2 })
  let resolveStart!: (snapshot: RecordSnapshot) => void
  request
    .mockResolvedValueOnce(prepared)
    .mockRejectedValueOnce({ message: '未能写入首帧。' })
    .mockReturnValueOnce(new Promise((resolve) => (resolveStart = resolve)))

  await media.prepareRecording()
  await media.startRecording()
  expect(media.error.value).toBe('未能写入首帧。')
  expect(media.session.value).toEqual({ kind: 'recording', snapshot: prepared })
  expect(syncCapture).not.toHaveBeenCalled()
  await vi.advanceTimersByTimeAsync(1_500)

  const starting = media.startRecording({ fps: 30, showCursor: false, showClicks: true })
  expect(media.action.value).toBe('start-recording')
  expect(media.session.value).toEqual({ kind: 'recording', snapshot: prepared })
  await media.startRecording({ fps: 5, showCursor: true, showClicks: false })
  expect(request.mock.calls).toEqual([
    ['record_prepare', { sessionId: 'capture-session', expectedRevision: 3 }],
    ['record_start', { sessionId: 'record-session', fps: 20, showCursor: true, showClicks: true }],
    ['record_start', { sessionId: 'record-session', fps: 30, showCursor: false, showClicks: true }],
  ])
  resolveStart(recording)
  await starting

  expect(media.action.value).toBeNull()
  expect(media.session.value).toEqual({ kind: 'recording', snapshot: recording })
  expect(media.error.value).toBe('')
})

it.each([
  { showCursor: false, showClicks: true },
  { showCursor: true, showClicks: false },
  { showCursor: false, showClicks: false },
])('passes the cursor and click settings independently: %j', async (settings) => {
  const { media } = setup()
  request
    .mockResolvedValueOnce(record({ state: 'prepared' }))
    .mockResolvedValueOnce(record({ revision: 2 }))

  await media.prepareRecording()
  await media.startRecording({ fps: 15, ...settings })

  expect(request).toHaveBeenLastCalledWith('record_start', {
    sessionId: 'record-session',
    fps: 15,
    ...settings,
  })
})

it('returns to editing while the first frame is pending and ignores a late startup response', async () => {
  const { media, syncCapture } = setup()
  let resolveStart!: (snapshot: RecordSnapshot) => void
  request
    .mockResolvedValueOnce(record({ state: 'prepared' }))
    .mockReturnValueOnce(new Promise((resolve) => (resolveStart = resolve)))
    .mockResolvedValueOnce(record({ revision: 2, state: 'cancelled' }))

  await media.prepareRecording()
  const starting = media.startRecording()
  await media.returnOnEscape()
  expect(request).toHaveBeenLastCalledWith('record_control', {
    sessionId: 'record-session',
    action: 'cancel',
  })
  expect(syncCapture).toHaveBeenCalledOnce()
  expect(media.mode.value).toBeNull()
  resolveStart(record({ revision: 2 }))
  await starting
  await vi.advanceTimersByTimeAsync(450)

  expect(media.mode.value).toBeNull()
  expect(request).toHaveBeenCalledTimes(3)
})

it('controls and re-exports a recording without mixing the capture and recording session IDs', async () => {
  const { media, syncCapture } = setup()
  const ready = record({ revision: 6, state: 'ready', recordingId: 'video-file' })
  let resolveGif!: (result: { saved: boolean }) => void
  request
    .mockResolvedValueOnce(record({ state: 'prepared' }))
    .mockResolvedValueOnce(record({ revision: 2 }))
    .mockResolvedValueOnce(record({ revision: 2, elapsedMs: 450 }))
    .mockResolvedValueOnce(record({ revision: 3, state: 'paused' }))
    .mockResolvedValueOnce(record({ revision: 4 }))
    .mockResolvedValueOnce(record({ revision: 5, state: 'finalizing' }))
    .mockResolvedValueOnce(ready)
    .mockResolvedValueOnce({ saved: false })
    .mockResolvedValueOnce({ saved: true })
    .mockReturnValueOnce(new Promise((resolve) => (resolveGif = resolve)))
    .mockResolvedValueOnce({ saved: true })
    .mockResolvedValueOnce(record({ revision: 8, state: 'cancelled' }))

  await media.prepareRecording()
  await media.startRecording()
  await media.returnOnEscape()
  await vi.advanceTimersByTimeAsync(450)
  expect(media.session.value).toEqual({
    kind: 'recording',
    snapshot: record({ revision: 2, elapsedMs: 450 }),
  })
  await media.recordControl('pause')
  await media.returnOnEscape()
  await media.recordControl('resume')
  await media.recordControl('stop')
  await vi.advanceTimersByTimeAsync(450)
  await media.returnOnEscape()
  await media.exportRecording('mp4')
  expect(media.session.value).toEqual({ kind: 'recording', snapshot: ready })
  expect(media.notice.value).toBe('已取消保存，可以重新保存。')
  await media.exportRecording('mp4')
  const saved = { kind: 'recording', snapshot: { ...ready, state: 'saved' } }
  expect(media.session.value).toEqual(saved)
  expect(media.notice.value).toBe('MP4 已保存。')

  const exporting = media.exportRecording('gif')
  expect(media.action.value).toBe('export-gif')
  await media.exportRecording('mp4')
  resolveGif({ saved: false })
  await exporting
  expect(media.error.value).toBe('')
  expect(media.notice.value).toBe('已取消保存，可以重新保存。')
  expect(media.session.value).toEqual(saved)
  await media.exportRecording('gif')
  expect(media.notice.value).toBe('GIF 已保存。')
  expect(media.session.value).toEqual(saved)
  await media.returnToEditor()

  expect(request.mock.calls).toEqual([
    ['record_prepare', { sessionId: 'capture-session', expectedRevision: 3 }],
    ['record_start', { sessionId: 'record-session', fps: 20, showCursor: true, showClicks: true }],
    ['record_get', { sessionId: 'record-session' }],
    ['record_control', { sessionId: 'record-session', action: 'pause' }],
    ['record_control', { sessionId: 'record-session', action: 'resume' }],
    ['record_control', { sessionId: 'record-session', action: 'stop' }],
    ['record_get', { sessionId: 'record-session' }],
    ['record_export', { recordingId: 'video-file', format: 'mp4' }],
    ['record_export', { recordingId: 'video-file', format: 'mp4' }],
    ['record_export', { recordingId: 'video-file', format: 'gif' }],
    ['record_export', { recordingId: 'video-file', format: 'gif' }],
    ['record_control', { sessionId: 'record-session', action: 'cancel' }],
  ])
  expect(syncCapture).toHaveBeenCalledOnce()
  expect(media.mode.value).toBeNull()
})

it('ignores a delayed sampling result after the capture session becomes inactive', async () => {
  const { media } = setup()
  let resolveSample!: (snapshot: LongshotSnapshot) => void
  request
    .mockResolvedValueOnce(longshot())
    .mockReturnValueOnce(new Promise((resolve) => (resolveSample = resolve)))

  await media.startLongshot('vertical')
  await vi.advanceTimersByTimeAsync(150)
  media.reset()
  resolveSample(longshot({ revision: 2, match: 'unmatched' }))
  await vi.advanceTimersByTimeAsync(1_500)

  expect(media.mode.value).toBeNull()
  expect(media.session.value).toBeNull()
  expect(request).toHaveBeenCalledTimes(2)
})
