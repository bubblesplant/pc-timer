import type { ImageRef } from '../toolbox/toolboxApi'
import { computed, onScopeDispose, shallowRef, watch } from 'vue'
import { readImageUrl, sameImage } from '../toolbox/toolboxApi'
import { decodePngPreview, usePngPreview } from './usePngPreview'
import type { PreviewElement } from './previewElement'
import { previewHeight, previewWidth } from './previewElement'

interface ImagePreview {
  image: ImageRef
  element: PreviewElement
}

interface DetailPreview {
  image: ImageRef
  element: HTMLImageElement
}

export function useZoomedImagePreview(
  preview: () => ImagePreview | null,
  needsDetail: () => boolean,
) {
  const { replace } = usePngPreview()
  const detail = shallowRef<DetailPreview | null>(null)
  let requested: { image: ImageRef } | undefined

  watch(
    [() => preview()?.image.assetId, () => preview()?.image.revision, needsDetail],
    async ([_assetId, _revision, needed]) => {
      const current = preview()
      if (requested && !sameImage(requested.image, current?.image ?? null)) {
        requested = undefined
        detail.value = null
        replace()
      }
      if (!needed || !current || requested) return
      const { image, element } = current
      if (previewWidth(element) >= image.widthPx && previewHeight(element) >= image.heightPx) return

      const request = { image }
      requested = request
      const isCurrent = () => requested === request && sameImage(image, preview()?.image ?? null)
      const url = await readImageUrl(image, 'full').catch(() => null)
      if (!url) return
      if (!isCurrent()) {
        replace(url, false)
        return
      }
      const decoded = await decodePngPreview(url).catch(() => null)
      if (!decoded) return
      const keep = isCurrent()
      replace(url, keep)
      if (keep) detail.value = { image, element: decoded }
    },
    { immediate: true },
  )

  onScopeDispose(() => {
    requested = undefined
    detail.value = null
  })

  return computed(() => {
    const current = detail.value
    return needsDetail() && current && sameImage(current.image, preview()?.image ?? null)
      ? current.element
      : null
  })
}
