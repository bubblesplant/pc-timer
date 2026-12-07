import type { LongshotSnapshot, ScrollAxis } from './captureMedia'
import type { LongshotAtlas } from './longshotAtlas'
import { onScopeDispose, ref, shallowRef, watch } from 'vue'
import { readLongshotUrl, toolboxError } from '../toolbox/toolboxApi'
import { isRetryableLongshotBusy, sameLongshotContent } from './captureMedia'
import { appendLongshotStrip } from './longshotAtlas'
import { decodePngPreview } from './usePngPreview'

const maxEdgePx = 512
const busyRetryDelays = [100, 180]

export function useLongshotPreview(
  snapshot: () => LongshotSnapshot | null,
  enabled: () => boolean,
  axis: () => ScrollAxis,
) {
  const preview = shallowRef<(LongshotSnapshot & { atlas: LongshotAtlas }) | null>(null)
  const loading = ref(false)
  const error = ref('')
  let requested: LongshotSnapshot | undefined
  let skipRetryDelay: (() => void) | undefined
  let pending = false
  let disposed = false

  function waitForRetry(delay: number) {
    return new Promise<void>((resolve) => {
      function resume() {
        skipRetryDelay = undefined
        resolve()
      }
      const timer = setTimeout(resume, delay)
      skipRetryDelay = () => {
        clearTimeout(timer)
        resume()
      }
    })
  }

  async function read(target: LongshotSnapshot, afterSections: number, isCurrent: () => boolean) {
    for (let attempt = 0; isCurrent(); attempt++) {
      try {
        return await readLongshotUrl(target.longshotId, afterSections, target.sections, maxEdgePx)
      } catch (failure) {
        const delay = busyRetryDelays[attempt]
        if (!isRetryableLongshotBusy(failure) || delay === undefined) throw failure
        if (isCurrent()) await waitForRetry(delay)
      }
    }
  }

  async function refresh(retry = false) {
    const target = snapshot()
    if (
      disposed ||
      pending ||
      !enabled() ||
      !target ||
      (!retry && sameLongshotContent(target, requested))
    )
      return

    const direction = axis()
    const previous = preview.value
    pending = true
    loading.value = true
    error.value = ''
    requested = target
    const isSameSession = () =>
      !disposed && target.longshotId === snapshot()?.longshotId && axis() === direction
    const isCurrent = () => isSameSession() && sameLongshotContent(target, snapshot())
    try {
      const next = await read(target, previous?.sections ?? 0, () => isCurrent() && enabled())
      if (!next) {
        if (isCurrent()) requested = undefined
        return
      }
      if (!isSameSession() || !enabled()) {
        URL.revokeObjectURL(next)
        if (isCurrent()) requested = undefined
        return
      }
      const image = await decodePngPreview(next)
      try {
        if (isSameSession() && enabled()) {
          const atlas = appendLongshotStrip(previous?.atlas, image, target, direction)
          preview.value = { ...target, atlas }
        } else if (isCurrent()) requested = undefined
      } finally {
        URL.revokeObjectURL(image.src)
      }
    } catch (failure) {
      if (isCurrent() && enabled()) error.value = toolboxError(failure, '暂时无法刷新长图预览。')
      else if (isCurrent()) requested = undefined
    } finally {
      pending = false
      if (!disposed) {
        loading.value = false
        void refresh()
      }
    }
  }

  watch(
    [() => snapshot()?.longshotId, () => snapshot()?.sections, axis],
    ([id, , direction], [previousId, , previousDirection]) => {
      skipRetryDelay?.()
      if (id !== previousId || direction !== previousDirection) {
        requested = undefined
        preview.value = null
      }
      error.value = ''
      void refresh()
    },
    { immediate: true },
  )
  watch(enabled, () => {
    skipRetryDelay?.()
    void refresh()
  })
  onScopeDispose(() => {
    disposed = true
    skipRetryDelay?.()
    preview.value = null
  })

  return { preview, loading, error, retry: () => void refresh(true) }
}
