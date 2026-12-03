<script setup vapor lang="ts">
import type { Point } from '../toolbox/toolboxApi'
import { computed, onMounted, useTemplateRef } from 'vue'

const props = defineProps<{
  position: Point
  imageWidth: number
  imageHeight: number
  surfaceWidth: number
  fontSize: number
  color: string
  readonly?: boolean
}>()

const text = defineModel<string>({ required: true })
const composing = defineModel<boolean>('composing', { required: true })
const field = useTemplateRef<HTMLTextAreaElement>('field')
const style = computed(() => ({
  '--text-left': `${(props.position.x / props.imageWidth) * 100}%`,
  '--text-top': `${(props.position.y / props.imageHeight) * 100}%`,
  fontSize: `${Math.max(1, (props.fontSize * props.surfaceWidth) / props.imageWidth)}px`,
  color: props.color,
}))

onMounted(() => {
  const input = field.value
  if (!input) return
  input.focus({ preventScroll: true })
  input.setSelectionRange(text.value.length, text.value.length)
})
</script>

<template>
  <textarea
    ref="field"
    v-model="text"
    class="annotation-text-input"
    :style="style"
    :readonly="readonly"
    rows="1"
    wrap="off"
    maxlength="512"
    spellcheck="false"
    aria-label="标注文字"
    aria-description="Enter 换行，Esc 结束并保留"
    placeholder="输入文字"
    @compositionstart="composing = true"
    @compositionend="composing = false"
  />
</template>

<style scoped>
.annotation-text-input {
  --text-width: calc(100% - var(--text-left));
  --text-height: calc(100% - var(--text-top));

  position: absolute;
  z-index: 1;
  top: var(--text-top);
  left: var(--text-left);
  field-sizing: content;
  min-width: min(5em, var(--text-width));
  max-width: var(--text-width);
  min-height: min(1lh, var(--text-height));
  max-height: var(--text-height);
  margin: 0;
  padding: 0;
  resize: none;
  overflow: auto;
  border: 0;
  border-radius: 2px;
  outline: 1px dashed var(--selection);
  outline-offset: 1px;
  background: transparent;
  caret-color: currentcolor;
  font-family: 'Microsoft YaHei UI', sans-serif;
  font-weight: 400;
  line-height: 2;
  text-align: left;
  user-select: text;
}

.annotation-text-input::placeholder {
  color: currentcolor;
  font-size: max(12px, 1em);
  opacity: 0.65;
}

.annotation-text-input:focus {
  outline-style: solid;
}
</style>
