import { onScopeDispose, readonly, shallowRef } from 'vue'

export async function decodePngPreview(url: string) {
  const image = new Image()
  image.alt = ''
  image.draggable = false
  image.src = url
  try {
    await image.decode()
    return image
  } catch (failure) {
    URL.revokeObjectURL(url)
    throw failure
  }
}

export function usePngPreview() {
  const url = shallowRef('')
  let disposed = false

  function replace(next = '', current = true) {
    if (disposed || !current) {
      if (next) URL.revokeObjectURL(next)
      return
    }
    if (url.value === next) return
    if (url.value) URL.revokeObjectURL(url.value)
    url.value = next
  }

  onScopeDispose(() => {
    replace()
    disposed = true
  })

  return { url: readonly(url), replace }
}
