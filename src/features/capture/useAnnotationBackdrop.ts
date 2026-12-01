import type { Ref } from 'vue'
import type { ImageRef } from '../toolbox/toolboxApi'
import { shallowRef, watch } from 'vue'
import { readImageUrl } from '../toolbox/toolboxApi'

export function useAnnotationBackdrop(image: () => ImageRef, selectedIndex: Ref<number | null>) {
  const source = shallowRef<HTMLImageElement | null>(null)

  watch([() => image().assetId, selectedIndex], async ([_assetId, index], _old, cleanup) => {
    source.value = null
    if (index === null) return
    let keep = true
    let url: string | undefined
    cleanup(() => {
      keep = false
      if (url) URL.revokeObjectURL(url)
    })
    try {
      url = await readImageUrl(image(), 'preview', 1920, index)
      if (!keep) {
        URL.revokeObjectURL(url)
        return
      }
      const backdrop = new Image()
      backdrop.src = url
      await backdrop.decode()
      if (keep) source.value = backdrop
    } catch {
      if (url && keep) {
        URL.revokeObjectURL(url)
        url = undefined
      }
    }
  })

  return source
}
