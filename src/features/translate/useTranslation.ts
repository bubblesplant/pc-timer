import type { JobSnapshot } from '../toolbox/toolboxApi'
import type {
  ProfileId,
  ServiceProfiles,
  SourceLanguage,
  TargetLanguage,
  TranslationResult,
} from './translationOptions'
import { computed, onUnmounted, ref, shallowRef, watch } from 'vue'
import { useImageJob } from '../capture/useImageJob'
import { toolboxError, toolboxRequest } from '../toolbox/toolboxApi'
import { translationByteLimit } from './translationOptions'

type SettingsOperation = 'load' | 'model' | 'saveSecret' | 'removeSecret'

export function useTranslation(desktop: boolean) {
  const profiles = shallowRef<ServiceProfiles | null>(null)
  const settingsPending = ref<SettingsOperation | null>(null)
  const settingsError = ref('')
  const profileId = ref<ProfileId>('baidu')
  const sourceLanguage = ref<SourceLanguage>('auto')
  const targetLanguage = ref<TargetLanguage>('zh-CN')
  const sourceText = ref('')
  const result = shallowRef<TranslationResult | null>(null)
  const error = ref('')
  const notice = ref('')
  const copying = ref(false)
  const configured = computed(() => profiles.value?.[profileId.value].configured ?? false)
  const bytes = computed(() => new TextEncoder().encode(sourceText.value).length)
  const job = useImageJob()
  const canTranslate = computed(
    () =>
      desktop &&
      configured.value &&
      !settingsPending.value &&
      !job.pending.value &&
      !copying.value &&
      Boolean(sourceText.value.trim()) &&
      bytes.value <= translationByteLimit,
  )
  let version = 0
  let disposed = false

  function invalidateResult() {
    version++
    result.value = null
    notice.value = ''
    error.value = ''
    void job.cancel()
  }

  watch([profileId, sourceLanguage, targetLanguage, sourceText], invalidateResult, {
    flush: 'sync',
  })

  function setSourceText(text: string) {
    sourceText.value = text
  }

  async function settingsRequest(
    operation: SettingsOperation,
    request: () => Promise<ServiceProfiles>,
    fallback: string,
  ) {
    if (
      !desktop ||
      disposed ||
      settingsPending.value ||
      (operation !== 'load' && job.pending.value)
    )
      return false
    settingsError.value = ''
    settingsPending.value = operation
    try {
      const next = await request()
      if (disposed) return false
      const previous = profiles.value
      profiles.value = next
      const modelChanged =
        previous?.llm.baseUrl !== next.llm.baseUrl || previous?.llm.model !== next.llm.model
      if (
        operation !== 'load' &&
        (previous?.[profileId.value].configured !== next[profileId.value].configured ||
          (profileId.value === 'llm' && modelChanged))
      ) {
        invalidateResult()
      }
      return true
    } catch (failure) {
      if (!disposed) settingsError.value = toolboxError(failure, fallback)
      return false
    } finally {
      if (!disposed) settingsPending.value = null
    }
  }

  function loadProfiles() {
    if (profiles.value) return
    return settingsRequest(
      'load',
      () => toolboxRequest<ServiceProfiles>('service_profiles_get'),
      '无法读取翻译服务配置。',
    )
  }

  function saveModel(baseUrl: string, model: string) {
    return settingsRequest(
      'model',
      () => toolboxRequest<ServiceProfiles>('service_profiles_set', { baseUrl, model }),
      '无法保存模型配置。',
    )
  }

  function saveSecret(profileId: ProfileId, secret: string) {
    if (!secret.trim()) return Promise.resolve(false)
    return settingsRequest(
      'saveSecret',
      () => toolboxRequest<ServiceProfiles>('service_secret_set', { profileId, secret }),
      '无法保存翻译凭据。',
    )
  }

  function removeSecret(profileId: ProfileId) {
    return settingsRequest(
      'removeSecret',
      () => toolboxRequest<ServiceProfiles>('service_secret_remove', { profileId }),
      '无法移除翻译凭据。',
    )
  }

  async function translate() {
    if (disposed || !canTranslate.value) return
    const submitted = ++version
    const request = {
      profileId: profileId.value,
      text: sourceText.value,
      sourceLanguage: sourceLanguage.value,
      targetLanguage: targetLanguage.value,
    }
    const current = () => !disposed && submitted === version
    result.value = null
    notice.value = ''
    error.value = ''
    try {
      const snapshot = await job.run(() =>
        toolboxRequest<JobSnapshot<TranslationResult>>('translate_text', request),
      )
      if (!current() || !snapshot) return
      if (snapshot.state === 'failed') throw snapshot.error
      if (snapshot.state === 'cancelled') notice.value = '已取消翻译。'
      if (snapshot.state === 'succeeded') {
        if (!snapshot.result) throw new Error('没有收到译文，请重试。')
        result.value = snapshot.result
      }
    } catch (failure) {
      if (current()) error.value = toolboxError(failure, '翻译失败，请重试。')
    }
  }

  async function copyResult() {
    const text = result.value?.translatedText
    if (!desktop || disposed || !text || copying.value) return
    const submitted = version
    copying.value = true
    error.value = ''
    notice.value = ''
    try {
      await toolboxRequest('text_copy', { text })
      if (!disposed && submitted === version) notice.value = '译文已复制。'
    } catch (failure) {
      if (!disposed && submitted === version) error.value = toolboxError(failure, '无法复制译文。')
    } finally {
      if (!disposed) copying.value = false
    }
  }

  onUnmounted(() => {
    disposed = true
  })

  return {
    desktop,
    profiles,
    settingsPending,
    settingsError,
    profileId,
    sourceLanguage,
    targetLanguage,
    sourceText,
    bytes,
    result,
    error,
    notice,
    copying,
    configured,
    canTranslate,
    translating: job.pending,
    cancelling: job.cancelling,
    cancelError: job.cancelError,
    setSourceText,
    loadProfiles,
    saveModel,
    saveSecret,
    removeSecret,
    translate,
    cancel: job.cancel,
    copyResult,
  }
}

export type TranslationController = ReturnType<typeof useTranslation>
