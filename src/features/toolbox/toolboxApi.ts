import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'

export type ToolboxPage = 'clock' | 'clicker' | 'capture' | 'pin' | 'translate' | 'settings'

export interface CommandError {
  code: string
  message: string
  retryable: boolean
}

export interface Point {
  x: number
  y: number
}

export interface Rect extends Point {
  width: number
  height: number
}

export interface ImageRef {
  assetId: string
  revision: number
  widthPx: number
  heightPx: number
}

export interface MonitorSnapshot {
  monitorId: string
  boundsPx: Rect
  workAreaPx: Rect
  scaleFactor: number
  previewWidthPx: number
  previewHeightPx: number
}

export type CapturePurpose = 'screenshot' | 'recording' | 'collage'

export interface CaptureSnapshot {
  sessionId: string
  revision: number
  state: 'preparing' | 'selecting' | 'editing' | 'finished' | 'cancelled' | 'failed'
  purpose: CapturePurpose
  topologyEpoch: number
  monitors: MonitorSnapshot[]
  snapWindows: Rect[]
  selection: Rect | null
  editorMonitorId: string | null
  editorBoundsPx: Rect | null
  image: ImageRef | null
  error: CommandError | null
}

export interface Capabilities {
  captureModes: string[]
  imageFormats: string[]
  recordingFormats: string[]
  ocrLanguages: string[]
  disabledReasons: Record<string, string>
  limits: Record<string, number>
}

export interface JobSnapshot<Result> {
  jobId: string
  revision: number
  state: 'queued' | 'running' | 'succeeded' | 'failed' | 'cancelled'
  progress: number | null
  result: Result | null
  error: CommandError | null
}

export interface OcrWord {
  id: string
  text: string
  rect: Rect
}

export interface OcrResult {
  blocks: { id: string; text: string; words: OcrWord[] }[]
}

export interface Stroke {
  color: string
  widthPx: number
}

export type Annotation =
  | { kind: 'rectangle'; bounds: Rect; stroke: Stroke }
  | { kind: 'arrow'; start: Point; end: Point; stroke: Stroke }
  | { kind: 'pen'; points: Point[]; stroke: Stroke }
  | { kind: 'text'; position: Point; text: string; color: string; fontSizePx: number }
  | { kind: 'mosaic'; bounds: Rect; blockSizePx: number }
  | { kind: 'mosaicBrush'; points: Point[]; widthPx: number; blockSizePx: number }

export type EditChange =
  | { kind: 'apply'; operation: Annotation }
  | { kind: 'replace'; index: number; operation: Annotation }
  | { kind: 'undo' | 'redo' }

export type ShortcutAction = 'captureRegion' | 'toggleAutoClicker' | 'pinClipboard'

export interface ShortcutBinding {
  actionId: ShortcutAction
  chord: string | null
  registered: boolean
  warning?: string | null
}

export interface ShortcutSnapshot {
  revision: number
  bindings: ShortcutBinding[]
  recording: { captureId: string; actionId: ShortcutAction } | null
}

export function toolboxRequest<Result>(command: string, request?: Record<string, unknown>) {
  return invoke<Result>(command, request ? { request } : undefined)
}

export function toolboxListen<Payload>(event: string, handle: (payload: Payload) => void) {
  return listen<Payload>(event, ({ payload }) => handle(payload), {
    target: getCurrentWindow().label,
  })
}

export function toolboxError(error: unknown, fallback: string) {
  if (typeof error === 'string' && error) return error
  if (
    error &&
    typeof error === 'object' &&
    'message' in error &&
    typeof error.message === 'string'
  ) {
    return error.message
  }
  return fallback
}

export function sameImage(first: ImageRef | null, second: ImageRef | null) {
  return first?.assetId === second?.assetId && first?.revision === second?.revision
}

export function activeCapture(snapshot: CaptureSnapshot) {
  return ['preparing', 'selecting', 'editing'].includes(snapshot.state)
}

export function activeJob<Result>(snapshot: JobSnapshot<Result>) {
  return snapshot.state === 'queued' || snapshot.state === 'running'
}

async function objectUrl(command: string, request: Record<string, unknown>, type: string) {
  const bytes = await toolboxRequest<ArrayBuffer | Uint8Array>(command, request)
  const buffer = bytes instanceof ArrayBuffer ? bytes : Uint8Array.from(bytes).buffer
  return URL.createObjectURL(new Blob([buffer], { type }))
}

function pngObjectUrl(command: string, request: Record<string, unknown>) {
  return objectUrl(command, request, 'image/png')
}

export function readImageUrl(
  image: ImageRef,
  variant: 'full' | 'preview' | 'thumbnail',
  maxEdgePx?: number,
  omitAnnotation?: number,
) {
  return pngObjectUrl('image_read', { image, variant, maxEdgePx, omitAnnotation })
}

export function readCaptureUrl(sessionId: string, monitorId: string, maxEdgePx: number) {
  return objectUrl('capture_read', { sessionId, monitorId, maxEdgePx }, 'image/bmp')
}

export function readLongshotUrl(
  longshotId: string,
  afterSections: number,
  expectedSections: number,
  maxEdgePx: number,
) {
  return pngObjectUrl('longshot_preview', {
    longshotId,
    afterSections,
    expectedSections,
    maxEdgePx,
  })
}
