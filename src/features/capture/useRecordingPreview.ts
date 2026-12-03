import { ref, shallowRef, watch } from 'vue'
import { toolboxError, toolboxRequest } from '../toolbox/toolboxApi'

type Preview =
  | { state: 'loading' }
  | { state: 'ready'; url: string }
  | { state: 'error'; message: string }

export function useRecordingPreview(recordingId: () => string) {
  const preview = shallowRef<Preview>({ state: 'loading' })
  const attempt = ref(0)

  watch(
    [recordingId, attempt],
    async ([id], _previous, cleanup) => {
      let current = true
      cleanup(() => {
        current = false
      })
      preview.value = { state: 'loading' }
      try {
        const { url } = await toolboxRequest<{ url: string }>('record_preview', { recordingId: id })
        if (!url) throw new Error('录屏预览地址不可用。')
        if (current) preview.value = { state: 'ready', url }
      } catch (failure) {
        if (current) {
          preview.value = { state: 'error', message: toolboxError(failure, '无法加载录屏预览。') }
        }
      }
    },
    { immediate: true },
  )

  function retry() {
    if (preview.value.state === 'error') attempt.value++
  }

  function playbackFailed() {
    if (preview.value.state === 'ready') {
      preview.value = { state: 'error', message: '无法播放这段录屏。' }
    }
  }

  return { preview, retry, playbackFailed }
}
