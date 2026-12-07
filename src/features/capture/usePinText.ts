import type { ImageRef, JobSnapshot, OcrResult } from '../toolbox/toolboxApi'
import type { OcrDocument, OcrTextRange } from './ocrWords'
import { computed, onScopeDispose, ref, shallowRef } from 'vue'
import { toolboxError, toolboxRequest } from '../toolbox/toolboxApi'
import { ocrDocument } from './ocrWords'
import { useImageJob } from './useImageJob'

export interface PinTextSource {
  image: ImageRef
  ocrLanguages: string[]
  ocrUnavailable: string | null
}

interface PinTextOptions {
  source: () => PinTextSource | null
  clearMessages: () => void
  notice: (message: string) => void
  error: (message: string) => void
}

export function usePinText(options: PinTextOptions) {
  const job = useImageJob()
  const document = shallowRef<OcrDocument | null>(null)
  const selectable = ref(true)
  const copying = ref(false)
  const failure = ref('')
  const unavailable = computed(() => {
    const source = options.source()
    if (!source || source.ocrLanguages.length) return ''
    return source.ocrUnavailable || '当前版本没有可用的离线识字资源。'
  })
  const selection = shallowRef<OcrTextRange | null>(null)
  const selectedText = computed(() => {
    const range = selection.value
    return range ? document.value?.text.slice(range.start, range.end) || '' : ''
  })
  const progress = computed(() => {
    if (job.pending.value && (selectable.value || copying.value)) return '正在识别贴图文字…'
    return copying.value ? '正在复制文字…' : ''
  })
  let reading: Promise<OcrDocument | null> | null = null
  let disposed = false
  let copyVersion = 0

  onScopeDispose(() => {
    disposed = true
  })

  async function recognize(image: ImageRef, language: string) {
    const result = await job.run(() =>
      toolboxRequest<JobSnapshot<OcrResult>>('ocr_start', { image, language }),
    )
    if (disposed || !result) return null
    if (result.state === 'cancelled') {
      failure.value = '贴图文字识别已取消。'
      return null
    }
    if (result.state !== 'succeeded' || !result.result) throw result.error
    document.value = ocrDocument(result.result)
    return document.value
  }

  function readDocument() {
    if (document.value) return Promise.resolve(document.value)
    if (reading) return reading
    const source = options.source()
    if (!source) return Promise.resolve(null)
    const languages = source.ocrLanguages
    const language = languages.includes('eng+chi_sim') ? 'eng+chi_sim' : languages[0]
    if (!language) return Promise.resolve(null)
    failure.value = ''
    reading = recognize(source.image, language)
      .catch((reason: unknown) => {
        if (!disposed) failure.value = toolboxError(reason, '无法识别贴图文字。')
        return null
      })
      .finally(() => {
        reading = null
      })
    return reading
  }

  function prepare() {
    if (!selectable.value || reading || document.value || failure.value || unavailable.value) return
    void readDocument().then((result) => {
      if (disposed || !selectable.value || copying.value || !result) return
      if (!result.text.trim()) options.notice('这张贴图里没识别到文字。')
      else if (!result.words.length) options.notice('未定位到文字位置，可按 Shift+C 复制全文。')
    })
  }

  function retry() {
    if (!selectable.value || !failure.value || reading) return
    options.clearMessages()
    failure.value = ''
    prepare()
  }

  async function copy(scope: 'selection' | 'all') {
    if (copying.value || disposed || !options.source()) return
    const chosen = scope === 'selection' ? selectedText.value : ''
    if (scope === 'selection' && !chosen) return
    const version = ++copyVersion
    const current = () => !disposed && version === copyVersion
    copying.value = true
    options.clearMessages()
    try {
      const text = chosen || (await readDocument())?.text
      if (!current()) return
      if (text === undefined) {
        const issue = unavailable.value || failure.value
        if (issue && !selectable.value) options.error(issue)
        return
      }
      if (!text) {
        options.notice('这张贴图里没识别到文字。')
        return
      }
      await toolboxRequest('text_copy', { text })
      if (current()) options.notice(scope === 'selection' ? '已复制选中文字。' : '已复制全文。')
    } catch (failure) {
      if (current()) options.error(toolboxError(failure, '无法复制贴图文字。'))
    } finally {
      if (current()) copying.value = false
    }
  }

  function cancelCopy() {
    copyVersion++
    copying.value = false
  }

  function toggleSelectable() {
    selectable.value = !selectable.value
    selection.value = null
    options.clearMessages()
    if (selectable.value) prepare()
  }

  function selectAll() {
    const length = selectable.value ? (document.value?.text.length ?? 0) : 0
    if (length) selection.value = { start: 0, end: length }
  }

  return {
    document,
    selectable,
    selection,
    selectedText,
    recognizing: job.pending,
    copying,
    progress,
    failure,
    unavailable,
    prepare,
    retry,
    copy,
    cancelCopy,
    toggleSelectable,
    selectAll,
  }
}
