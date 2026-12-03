import type { Ref } from 'vue'
import type { ImageRef } from '../toolbox/toolboxApi'
import { computed, ref, shallowRef, watch } from 'vue'
import { readImageUrl, sameImage } from '../toolbox/toolboxApi'
import { decodePngPreview } from './usePngPreview'

export function useAnnotationBackdrop(
  image: () => ImageRef | null,
  selectedIndex: Ref<number | null>,
) {
  const source = shallowRef<{
    image: ImageRef
    index: number
    element: HTMLImageElement | null
  } | null>(null)
  const attempt = ref(0)

  watch(
    [() => image()?.assetId, () => image()?.revision, selectedIndex, attempt],
    async ([_assetId, _revision, index], _old, cleanup) => {
      source.value = null
      const current = image()
      if (!current || index === null) return
      let keep = true
      let preparedUrl: string | undefined
      cleanup(() => {
        keep = false
        if (preparedUrl) URL.revokeObjectURL(preparedUrl)
      })
      try {
        const url = await readImageUrl(current, 'preview', 1920, index)
        if (!keep) {
          URL.revokeObjectURL(url)
          return
        }
        const element = await decodePngPreview(url)
        if (!keep) {
          URL.revokeObjectURL(url)
          return
        }
        preparedUrl = url
        source.value = { image: current, index, element }
      } catch {
        if (keep) source.value = { image: current, index, element: null }
      }
    },
  )

  const current = computed(() => {
    const preview = source.value
    return preview && preview.index === selectedIndex.value && sameImage(preview.image, image())
      ? preview
      : null
  })
  return {
    element: computed(() => current.value?.element ?? null),
    failed: computed(() => current.value?.element === null),
    retry: () => {
      attempt.value += 1
    },
  }
}
