<script setup vapor lang="ts">
import type { TranslationController } from './useTranslation'
import { computed, onMounted } from 'vue'
import ToolboxIcon from '../toolbox/ToolboxIcon.vue'
import {
  translationByteLimit,
  translationLanguages,
  translationServices,
} from './translationOptions'

const props = defineProps<{ controller: TranslationController }>()
const emit = defineEmits<{ settings: [] }>()
const {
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
  translating,
  cancelling,
  cancelError,
  loadProfiles,
  translate,
  cancel,
  copyResult,
} = props.controller

const destination = computed(() => {
  if (profileId.value === 'llm' && profiles.value?.llm.baseUrl) {
    try {
      return new URL(profiles.value.llm.baseUrl).origin
    } catch {
      return '大模型服务'
    }
  }
  return translationServices.find((service) => service.id === profileId.value)?.name
})
const detected = computed(
  () =>
    translationLanguages.find((language) => language.code === result.value?.detectedLanguage)?.name,
)
const tooLong = computed(() => bytes.value > translationByteLimit)

function translateWithKey(event: KeyboardEvent) {
  if (event.isComposing || event.repeat || event.keyCode === 229) return
  event.preventDefault()
  void translate()
}

onMounted(() => void loadProfiles())
</script>

<template>
  <form
    class="toolbox-paper translation-workspace"
    aria-label="文字翻译"
    @submit.prevent="translate"
  >
    <div class="translation-tools">
      <label>
        <span>翻译服务</span>
        <select v-model="profileId">
          <option v-for="service in translationServices" :key="service.id" :value="service.id">
            {{ service.name }}{{ profiles && !profiles[service.id].configured ? '（未配置）' : '' }}
          </option>
        </select>
      </label>
      <button type="button" class="toolbox-button" @click="emit('settings')">
        <ToolboxIcon name="settings" />配置服务
      </button>
    </div>

    <div class="translation-sheet">
      <section class="translation-page" aria-labelledby="translate-original-label">
        <header>
          <label id="translate-original-label" for="translate-original">原文</label>
          <select v-model="sourceLanguage" aria-label="原文语言">
            <option value="auto">自动识别</option>
            <option
              v-for="language in translationLanguages"
              :key="language.code"
              :value="language.code"
            >
              {{ language.name }}
            </option>
          </select>
        </header>
        <textarea
          id="translate-original"
          v-model="sourceText"
          placeholder="输入或粘贴要翻译的文字"
          :aria-invalid="tooLong || undefined"
          :aria-describedby="tooLong ? 'translate-length-warning' : undefined"
          spellcheck="false"
          @keydown.ctrl.enter="translateWithKey"
        />
      </section>

      <section class="translation-page translation-result" aria-labelledby="translate-result-label">
        <header>
          <label id="translate-result-label" for="translate-result">译文</label>
          <select v-model="targetLanguage" aria-label="目标语言">
            <option
              v-for="language in translationLanguages"
              :key="language.code"
              :value="language.code"
            >
              {{ language.name }}
            </option>
          </select>
        </header>
        <textarea
          id="translate-result"
          :value="result?.translatedText || ''"
          :placeholder="translating ? '正在等待服务返回译文…' : '译文会显示在这里'"
          spellcheck="false"
          readonly
        />
      </section>
    </div>

    <div class="translation-actions">
      <div class="translation-submit">
        <button
          type="submit"
          class="toolbox-button is-primary"
          :disabled="!canTranslate"
          title="Ctrl+Enter"
        >
          <ToolboxIcon name="translate" />{{ translating ? '翻译中…' : '翻译' }}
        </button>
        <button
          v-if="translating"
          type="button"
          class="toolbox-button"
          :disabled="cancelling"
          @click="cancel"
        >
          {{ cancelling ? '正在取消…' : '取消等待' }}
        </button>
        <span v-else-if="detected" class="toolbox-muted">识别为{{ detected }}</span>
      </div>
      <button
        type="button"
        class="toolbox-button"
        :disabled="!desktop || !result?.translatedText || copying"
        @click="copyResult"
      >
        <svg viewBox="0 0 24 24" fill="none" aria-hidden="true" focusable="false">
          <rect x="8" y="8" width="12" height="12" rx="2" />
          <path d="M16 5V4H4v12h1" />
        </svg>
        {{ copying ? '复制中…' : '复制译文' }}
      </button>
    </div>

    <p v-if="tooLong" id="translate-length-warning" class="toolbox-warning" role="status">
      原文有 {{ bytes }} 字节，单次最多 {{ translationByteLimit }} 字节，请分段翻译。
    </p>
    <p v-if="error || (translating && cancelError)" class="toolbox-warning" role="alert">
      {{ error || cancelError }}
    </p>
    <p v-if="notice" class="translation-notice" role="status">{{ notice }}</p>
    <p v-if="!desktop" class="toolbox-muted">网页预览不连接翻译服务，请打开 Windows 桌面版。</p>
    <p v-else-if="settingsPending === 'load'" class="toolbox-muted" role="status">
      正在读取翻译配置…
    </p>
    <div v-else-if="!profiles && settingsError" class="translation-submit">
      <p class="toolbox-warning" role="alert">{{ settingsError }}</p>
      <button type="button" class="toolbox-button" @click="loadProfiles">重试</button>
    </div>
    <p v-else-if="!configured" class="toolbox-muted">当前服务尚未配置。请先到设置填写凭据。</p>
    <p v-else class="toolbox-muted">点击翻译才会将原文发送至 {{ destination }}，不会发送截图。</p>
  </form>
</template>

<style scoped>
.translation-workspace {
  display: grid;
  max-width: 1040px;
  gap: 11px;
}

.translation-tools,
.translation-workspace label,
.translation-actions,
.translation-submit,
.translation-page header {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 9px;
  align-items: center;
}

.translation-tools,
.translation-actions,
.translation-page header {
  justify-content: space-between;
}

.translation-workspace select {
  max-width: 100%;
  min-height: 34px;
  padding: 3px 8px;
  border: 1px solid var(--control-edge);
  border-radius: 7px;
  background: var(--paper-bright);
  color: var(--ink);
  font: inherit;
  font-size: 13px;
  cursor: pointer;
}

.translation-workspace label {
  color: var(--ink);
  font-size: 14px;
  font-weight: 670;
}

.translation-sheet {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  padding: 1px;
  border: 1px solid var(--paper-edge);
  border-radius: 13px 8px 8px 13px;
  background: var(--paper-bright);
}

.translation-page {
  display: grid;
  min-width: 0;
  gap: 7px;
  padding: clamp(8px, 1.7vw, 15px);
}

.translation-result {
  border-inline-start: 1px solid var(--paper-edge);
  border-radius: 0 7px 7px 0;
  background: var(--paper-recessed);
}

.translation-page textarea {
  width: 100%;
  min-height: clamp(144px, 34vh, 380px);
  padding: 6px 3px;
  border: 0;
  border-radius: 4px;
  background: transparent;
  color: var(--ink);
  font: inherit;
  line-height: 1.65;
  resize: vertical;
}

.translation-page textarea::placeholder {
  color: var(--muted-ink);
}

.translation-notice {
  color: var(--success-ink);
  font-size: 13px;
}

@media (max-width: 610px) {
  .translation-sheet {
    grid-template-columns: minmax(0, 1fr);
    border-radius: 8px;
  }

  .translation-result {
    border-block-start: 1px solid var(--paper-edge);
    border-inline-start: 0;
    border-radius: 0 0 7px 7px;
  }

  .translation-page textarea {
    min-height: 112px;
  }
}
</style>
