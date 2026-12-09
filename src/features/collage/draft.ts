import type { ImageRef } from '../toolbox/toolboxApi'
import type { CollageItemSize, FreePlacements, LayoutSettings } from './layout'
import { boundsOf } from './layout'

export type BackgroundChoice = 'transparent' | 'automatic' | 'white' | 'black' | 'custom'

export interface CollageAsset {
  id: string
  image: ImageRef
  name: string
  source: 'file' | 'clipboard' | 'capture' | 'pin'
  edgeColor: string | null
}

export interface CollageSettings extends LayoutSettings {
  background: BackgroundChoice
  customColor: string
  lockedRatio: number | null
}

export interface CollageDraft {
  assetIds: string[]
  state: CollageSettings
}

export interface CollageSnapshot {
  assets: CollageAsset[]
  pendingIds: string[]
  draft: { assetIds: string[]; state: unknown } | null
  recoveryWarning?: string | null
}

export function emptyDraft(): CollageDraft {
  return {
    assetIds: [],
    state: {
      mode: 'vertical',
      alignment: 'center',
      gap: 12,
      individualGaps: null,
      padding: { top: 0, right: 0, bottom: 0, left: 0 },
      fixedWidth: null,
      fixedHeight: null,
      lockedRatio: null,
      background: 'transparent',
      customColor: '#E7EEF8',
      free: {},
    },
  }
}

function record(value: unknown): Record<string, unknown> {
  return value && typeof value === 'object' && !Array.isArray(value)
    ? (value as Record<string, unknown>)
    : {}
}

function finite(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value)
}

function coordinate(value: unknown): value is number {
  return finite(value) && Math.abs(value) <= Number.MAX_SAFE_INTEGER
}

export function nonnegativeInteger(value: unknown, fallback: number) {
  return finite(value) && Number.isSafeInteger(Math.round(value))
    ? Math.max(0, Math.round(value))
    : fallback
}

export function resizeCanvas(
  state: CollageSettings,
  axis: 'width' | 'height',
  value: number | null,
) {
  if (axis === 'width') {
    const height =
      value !== null && state.lockedRatio !== null
        ? Math.max(1, Math.round(value / state.lockedRatio))
        : state.fixedHeight
    return {
      ...state,
      fixedWidth: value,
      fixedHeight: height,
      lockedRatio: value === null ? null : state.lockedRatio,
    }
  }
  const width =
    value !== null && state.lockedRatio !== null
      ? Math.max(1, Math.round(value * state.lockedRatio))
      : state.fixedWidth
  return {
    ...state,
    fixedWidth: width,
    fixedHeight: value,
    lockedRatio: value === null ? null : state.lockedRatio,
  }
}

export function appendPlacements(items: CollageItemSize[], existing: FreePlacements, gap: number) {
  const placements = { ...existing }
  const current = Object.values(existing)
  const bounds = boundsOf(current)
  let x = current.length ? bounds.x + bounds.width + gap : 0
  for (const item of items) {
    if (placements[item.id]) continue
    placements[item.id] = { x, y: bounds.y, width: item.widthPx, height: item.heightPx }
    x += item.widthPx + gap
  }
  return placements
}

export function assetSize(asset: CollageAsset): CollageItemSize {
  return { id: asset.id, widthPx: asset.image.widthPx, heightPx: asset.image.heightPx }
}

export function readDraft(
  draft: NonNullable<CollageSnapshot['draft']>,
  assets: Map<string, CollageAsset>,
): CollageDraft {
  const defaults = emptyDraft().state
  const state = record(draft.state)
  const ids = Array.from(new Set(draft.assetIds.filter((id) => assets.has(id))))
  const insets = record(state.padding)
  const savedFree = record(state.free)
  const free: FreePlacements = {}
  for (const id of ids) {
    const { x, y, width, height } = record(savedFree[id])
    if (
      coordinate(x) &&
      coordinate(y) &&
      coordinate(width) &&
      coordinate(height) &&
      width >= 1 &&
      height >= 1
    ) {
      free[id] = { x, y, width, height }
    }
  }
  const mode = state.mode === 'horizontal' || state.mode === 'free' ? state.mode : defaults.mode
  const gap = nonnegativeInteger(state.gap, defaults.gap)
  const fixedWidth = Math.max(1, nonnegativeInteger(state.fixedWidth, 0))
  const fixedHeight = Math.max(1, nonnegativeInteger(state.fixedHeight, 0))
  return {
    assetIds: ids,
    state: {
      mode,
      gap,
      alignment:
        state.alignment === 'start' || state.alignment === 'end' ? state.alignment : 'center',
      individualGaps:
        state.individualGaps && typeof state.individualGaps === 'object'
          ? Object.fromEntries(
              Object.entries(record(state.individualGaps)).map(([key, value]) => [
                key,
                nonnegativeInteger(value, gap),
              ]),
            )
          : null,
      padding: {
        top: nonnegativeInteger(insets.top, 0),
        right: nonnegativeInteger(insets.right, 0),
        bottom: nonnegativeInteger(insets.bottom, 0),
        left: nonnegativeInteger(insets.left, 0),
      },
      fixedWidth: finite(state.fixedWidth) ? fixedWidth : null,
      fixedHeight: finite(state.fixedHeight) ? fixedHeight : null,
      lockedRatio:
        finite(state.lockedRatio) &&
        state.lockedRatio > 0 &&
        finite(state.fixedWidth) &&
        finite(state.fixedHeight)
          ? state.lockedRatio
          : null,
      background:
        state.background === 'automatic' ||
        state.background === 'white' ||
        state.background === 'black' ||
        state.background === 'custom'
          ? state.background
          : 'transparent',
      customColor:
        typeof state.customColor === 'string' && /^#[\da-f]{6}$/i.test(state.customColor)
          ? state.customColor
          : defaults.customColor,
      free:
        mode === 'free'
          ? appendPlacements(
              ids.map((id) => assetSize(assets.get(id)!)),
              free,
              gap,
            )
          : free,
    },
  }
}

export function backgroundColor(state: CollageSettings, assets: CollageAsset[]): string | null {
  switch (state.background) {
    case 'transparent':
      return null
    case 'white':
      return '#FFFFFF'
    case 'black':
      return '#000000'
    case 'custom':
      return state.customColor
    case 'automatic':
      return assets.find((asset) => asset.edgeColor !== null)?.edgeColor ?? null
  }
}
