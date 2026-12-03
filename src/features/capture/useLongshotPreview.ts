import type { LongshotSnapshot } from './captureMedia'
import { onScopeDispose, ref, shallowRef, watch } from 'vue'
import { readLongshotUrl, toolboxError } from '../toolbox/toolboxApi'
import { isRetryableLongshotBusy, sameLongshotContent } from './captureMedia'
import { decodePngPreview, usePngPreview } from './usePngPreview'

const maxEdgePx = 512
const busyRetryDelays = [100, 180]

export function useLongshotPreview(
  snapshot: () => LongshotSnapshot | null,
  enabled: () => boolean,
) {
  const { replace } = usePngPreview()
  const preview = shallowRef<(LongshotSnapshot & { url: string }) | null>(null)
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

  async function read(target: LongshotSnapshot, isCurrent: () => boolean) {
    for (let attempt = 0; isCurrent(); attempt++) {
      try {
        return await readLongshotUrl(target.longshotId, target.sections, maxEdgePx)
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

    pending = true
    loading.value = true
    error.value = ''
    requested = target
    const isSameSession = () => !disposed && target.longshotId === snapshot()?.longshotId
    const isCurrent = () => !disposed && sameLongshotContent(target, snapshot())
    try {
      const next = await read(target, () => isCurrent() && enabled())
      if (!next) {
        if (isCurrent()) requested = undefined
        return
      }
      if (!isSameSession()) {
        replace(next, false)
        return
      }
      const image = await decodePngPreview(next)
      const show = isSameSession()
      replace(image.src, show)
      if (show) preview.value = { ...target, url: image.src }
    } catch (failure) {
      if (isCurrent()) error.value = toolboxError(failure, '暂时无法刷新长图预览。')
    } finally {
      pending = false
      if (!disposed) {
        loading.value = false
        void refresh()
      }
    }
  }

  watch(
    [() => snapshot()?.longshotId, () => snapshot()?.sections],
    ([id], [previousId]) => {
      skipRetryDelay?.()
      if (id !== previousId) {
        requested = undefined
        preview.value = null
        replace()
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
