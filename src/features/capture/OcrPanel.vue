<script setup vapor lang="ts">
import type { OcrResult, OcrWord } from '../toolbox/toolboxApi'
import { computed, ref, watch } from 'vue'
import ToolboxIcon from '../toolbox/ToolboxIcon.vue'
import { ocrDocument, selectedWords } from './ocrWords'

const props = defineProps<{
  result: OcrResult | null
  languages: string[]
  busy: boolean
  error: string
  allowTranslation?: boolean
}>()
const emit = defineEmits<{
  scan: [language: string]
  highlight: [words: OcrWord[]]
  copy: [text: string]
  translate: [text: string]
  close: []
}>()

const language = ref('')
const text = ref('')
const selection = ref({ start: 0, end: 0 })
const original = computed(() => (props.result ? ocrDocument(props.result) : null))
const selectedText = computed(() => text.value.slice(selection.value.start, selection.value.end))
const textToTranslate = computed(() => selectedText.value || text.value)

watch(
  () => props.languages,
  (available) => {
    if (!available.includes(language.value)) {
      language.value =
        available.find((value) => value === 'eng+chi_sim' || value === 'chi_sim') ??
        available[0] ??
        ''
    }
  },
  { immediate: true },
)

watch(
  original,
  (document) => {
    text.value = document?.text ?? ''
    selection.value = { start: 0, end: 0 }
    emit('highlight', [])
  },
  { immediate: true },
)

function languageLabel(value: string) {
  if (value === 'chi_sim') return '简体中文'
  if (value === 'eng') return '英语'
  if (value === 'eng+chi_sim' || value === 'chi_sim+eng') return '简体中文与英语'
  return value
}

function updateSelection(event: Event) {
  const textarea = event.currentTarget as HTMLTextAreaElement
  text.value = textarea.value
  selection.value = { start: textarea.selectionStart, end: textarea.selectionEnd }
  const document = original.value
  emit(
    'highlight',
    document
      ? selectedWords(document, text.value, textarea.selectionStart, textarea.selectionEnd)
      : [],
  )
}
</script>

<template>
  <section class="toolbox-paper ocr-panel" aria-labelledby="ocr-heading">
    <header class="ocr-heading">
      <div>
        <h2 id="ocr-heading">本地识字</h2>
        <p class="toolbox-muted">图片和文字不会发送到网络。</p>
      </div>
      <button
        type="button"
        class="toolbox-button is-icon"
        aria-label="关闭识字"
        title="关闭识字"
        @click="emit('close')"
      >
        <ToolboxIcon name="close" />
      </button>
    </header>
    <div class="ocr-controls">
      <label>
        <span>识字语言</span>
        <select v-model="language" :disabled="busy || !languages.length">
          <option v-if="!languages.length" value="">语言资源不可用</option>
          <option v-for="value in languages" :key="value" :value="value">
            {{ languageLabel(value) }}
          </option>
        </select>
      </label>
      <button
        type="button"
        class="toolbox-button"
        :disabled="busy || !language"
        @click="emit('scan', language)"
      >
        {{ busy ? '处理中…' : result ? '重新识字' : '开始识字' }}
      </button>
    </div>
    <p v-if="error" class="toolbox-warning" role="alert">{{ error }}</p>
    <p v-else-if="result && !result.blocks.length" class="toolbox-muted" role="status">
      在这张图里没有找到文字。
    </p>
    <template v-if="result?.blocks.length">
      <textarea
        :value="text"
        rows="7"
        aria-label="识字结果，可校对或选择部分文字"
        spellcheck="false"
        @input="updateSelection"
        @select="updateSelection"
      />
      <div class="ocr-controls">
        <button
          type="button"
          class="toolbox-button"
          :disabled="busy || !text"
          @click="emit('copy', text)"
        >
          复制全文
        </button>
        <button
          type="button"
          class="toolbox-button is-primary"
          :disabled="busy || !selectedText"
          @click="emit('copy', selectedText)"
        >
          复制选中文字
        </button>
        <button
          v-if="allowTranslation"
          type="button"
          class="toolbox-button"
          :disabled="busy || !textToTranslate.trim()"
          title="只填入翻译页，不会立即发送"
          @click="emit('translate', textToTranslate)"
        >
          {{ selectedText ? '带入选中文字' : '带入翻译' }}
        </button>
      </div>
    </template>
  </section>
</template>

<style scoped>
.ocr-panel {
  display: grid;
  min-width: 0;
  gap: 8px;
  padding: 12px;
}

.ocr-heading,
.ocr-controls {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
  align-items: center;
  justify-content: space-between;
}

.ocr-controls label {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: center;
  font-size: 13px;
}

.ocr-panel textarea,
.ocr-controls select {
  min-width: 0;
  padding: 6px;
  border: 1px solid var(--control-edge);
  border-radius: 6px;
  background: var(--paper-bright);
  color: var(--ink);
  font: inherit;
  font-size: 13px;
}

.ocr-panel textarea {
  width: 100%;
  resize: vertical;
}
</style>
