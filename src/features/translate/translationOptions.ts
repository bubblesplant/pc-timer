export const translationServices = [
  { id: 'baidu', name: '百度翻译' },
  { id: 'google', name: '谷歌翻译' },
  { id: 'llm', name: '大模型翻译' },
] as const

export const translationLanguages = [
  { code: 'zh-CN', name: '简体中文' },
  { code: 'zh-TW', name: '繁体中文' },
  { code: 'en', name: '英语' },
  { code: 'ja', name: '日语' },
  { code: 'ko', name: '韩语' },
  { code: 'fr', name: '法语' },
  { code: 'de', name: '德语' },
  { code: 'es', name: '西班牙语' },
  { code: 'ru', name: '俄语' },
  { code: 'pt', name: '葡萄牙语' },
  { code: 'it', name: '意大利语' },
  { code: 'ar', name: '阿拉伯语' },
] as const

export const translationByteLimit = 6000

export type ProfileId = (typeof translationServices)[number]['id']
export type TargetLanguage = (typeof translationLanguages)[number]['code']
export type SourceLanguage = TargetLanguage | 'auto'

export interface ServiceProfiles {
  baidu: { configured: boolean }
  google: { configured: boolean }
  llm: { configured: boolean; hasSecret: boolean; baseUrl: string; model: string }
}

export interface TranslationResult {
  translatedText: string
  detectedLanguage: string | null
}
