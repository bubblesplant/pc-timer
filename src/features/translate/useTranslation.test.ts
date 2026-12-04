import type { JobSnapshot } from '../toolbox/toolboxApi'
import type { ServiceProfiles, TranslationResult } from './translationOptions'
import { beforeEach, expect, it, vi } from 'vite-plus/test'
import { toolboxRequest } from '../toolbox/toolboxApi'
import { useTranslation } from './useTranslation'

vi.mock('vue', async (importOriginal) => ({
  ...(await importOriginal<typeof import('vue')>()),
  onUnmounted: vi.fn(),
}))

vi.mock('../toolbox/toolboxApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../toolbox/toolboxApi')>()),
  toolboxRequest: vi.fn(),
}))

const request = vi.mocked(toolboxRequest)
const profiles: ServiceProfiles = {
  baidu: { configured: true },
  google: { configured: true },
  llm: { configured: false, hasSecret: false, baseUrl: '', model: '' },
}
const translated: JobSnapshot<TranslationResult> = {
  jobId: 'translation-test',
  revision: 3,
  state: 'succeeded',
  progress: 1,
  result: { translatedText: '早上好！', detectedLanguage: 'en' },
  error: null,
}

beforeEach(() => {
  request.mockReset().mockResolvedValueOnce(profiles)
})

it('only sends the current text and selected languages after a deliberate translation', async () => {
  const translation = useTranslation(true)
  await translation.loadProfiles()
  translation.setSourceText('Good morning!')
  translation.profileId.value = 'google'

  expect(request.mock.calls).toEqual([['service_profiles_get']])
  request.mockResolvedValueOnce(translated)
  await translation.translate()

  expect(request.mock.lastCall).toEqual([
    'translate_text',
    { profileId: 'google', text: 'Good morning!', sourceLanguage: 'auto', targetLanguage: 'zh-CN' },
  ])
  expect(translation.result.value).toEqual(translated.result)
  expect(translation.sourceText.value).toBe('Good morning!')
})

it('discards a previous request result when the original text changes before it returns', async () => {
  const translation = useTranslation(true)
  await translation.loadProfiles()
  translation.setSourceText('Draft')
  let resolve!: (response: JobSnapshot<TranslationResult>) => void
  request.mockReturnValueOnce(
    new Promise((resolveResult) => {
      resolve = resolveResult
    }),
  )

  const first = translation.translate()
  translation.setSourceText('Updated original')
  resolve(translated)
  await first

  expect(translation.result.value).toBeNull()
  expect(translation.sourceText.value).toBe('Updated original')
  expect(request).toHaveBeenCalledTimes(2)
})

it('preserves original text and does not try another service on error', async () => {
  const translation = useTranslation(true)
  await translation.loadProfiles()
  translation.setSourceText('Try again')
  request.mockResolvedValueOnce({
    ...translated,
    state: 'failed',
    result: null,
    error: { message: '检查 Token。' },
  })

  await translation.translate()

  expect(translation.sourceText.value).toBe('Try again')
  expect(translation.error.value).toBe('检查 Token。')
  expect(translation.result.value).toBeNull()
  expect(request).toHaveBeenCalledTimes(2)
})

it('counts UTF-8 bytes and prevents a browser preview or too-long text from making a request', async () => {
  const browser = useTranslation(false)
  browser.setSourceText('善待自己')
  await browser.loadProfiles()
  await browser.translate()

  expect(request).not.toHaveBeenCalled()

  const translation = useTranslation(true)
  await translation.loadProfiles()
  translation.setSourceText('你'.repeat(2001))
  await translation.translate()

  expect(translation.bytes.value).toBe(6003)
  expect(request).toHaveBeenCalledTimes(1)
})

it('does not let settings writes race the snapshot of an in-flight translation', async () => {
  const translation = useTranslation(true)
  await translation.loadProfiles()
  translation.setSourceText('Good morning!')
  let resolve!: (response: JobSnapshot<TranslationResult>) => void
  request.mockReturnValueOnce(
    new Promise((resolveResult) => {
      resolve = resolveResult
    }),
  )

  const translating = translation.translate()
  expect(await translation.saveModel('https://example.com/v1', 'example')).toBe(false)
  expect(await translation.saveSecret('baidu', 'replacement')).toBe(false)
  expect(await translation.removeSecret('google')).toBe(false)
  resolve(translated)
  await translating

  expect(request.mock.calls.map(([command]) => command)).toEqual([
    'service_profiles_get',
    'translate_text',
  ])
})
