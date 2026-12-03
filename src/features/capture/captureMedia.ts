import type { CommandError } from '../toolbox/toolboxApi'

export type ScrollAxis = 'vertical' | 'horizontal'

export interface LongshotSnapshot {
  longshotId: string
  revision: number
  sections: number
  widthPx: number
  heightPx: number
  viewportOffsetPx: number | null
  match: 'initial' | 'added' | 'unchanged' | 'unmatched' | 'limit'
}

export type RecordAction = 'pause' | 'resume' | 'stop'
export type RecordingFormat = 'mp4' | 'gif'

export const recordingFpsOptions = [5, 10, 15, 20, 25, 30] as const
export type RecordingFps = (typeof recordingFpsOptions)[number]

export interface RecordingOptions {
  fps: RecordingFps
  showCursor: boolean
  showClicks: boolean
}

export const defaultRecordingOptions: Readonly<RecordingOptions> = {
  fps: 20,
  showCursor: true,
  showClicks: true,
}

export interface RecordSnapshot {
  sessionId: string
  revision: number
  state:
    | 'prepared'
    | 'recording'
    | 'paused'
    | 'finalizing'
    | 'ready'
    | 'saved'
    | 'failed'
    | 'cancelled'
  elapsedMs: number
  recordingId: string | null
  error: CommandError | null
}

export type CaptureMediaMode = 'longshot' | 'recording'

export type CaptureMediaSession =
  | { kind: 'longshot'; snapshot: LongshotSnapshot }
  | { kind: 'recording'; snapshot: RecordSnapshot }

export type CaptureMediaAction =
  | 'start-longshot'
  | 'prepare-recording'
  | 'start-recording'
  | 'finish'
  | 'return'
  | `export-${RecordingFormat}`
  | RecordAction

export function isRetryableLongshotBusy(failure: unknown) {
  return (
    failure !== null &&
    typeof failure === 'object' &&
    'code' in failure &&
    failure.code === 'BUSY' &&
    'retryable' in failure &&
    failure.retryable === true
  )
}

export function sameLongshotContent(
  first: LongshotSnapshot | null | undefined,
  second: LongshotSnapshot | null | undefined,
) {
  return first?.longshotId === second?.longshotId && first?.sections === second?.sections
}
