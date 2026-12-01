<script setup vapor lang="ts">
import type { Annotation } from '../toolbox/toolboxApi'
import { computed, useId } from 'vue'
import { annotationSizeSteps } from './useAnnotationSizing'

defineProps<{
  tool: Exclude<Annotation['kind'], 'mosaicBrush'>
  selected?: boolean
  drawingTool?: boolean
  disabled?: boolean
}>()

const color = defineModel<string>('color', { required: true })
const strokeWidth = defineModel<number>('strokeWidth', { required: true })
const fontSize = defineModel<number>('fontSize', { required: true })
const mosaicMode = defineModel<'brush' | 'rectangle'>('mosaicMode', { required: true })
const brushWidth = defineModel<number>('brushWidth', { required: true })
const blockSize = defineModel<number>('blockSize', { required: true })

const swatches = [
  { label: '紫色', value: '#7746c6' },
  { label: '红色', value: '#d84454' },
  { label: '橙色', value: '#e88024' },
  { label: '绿色', value: '#24966d' },
  { label: '蓝色', value: '#326bd4' },
  { label: '黑色', value: '#19151e' },
  { label: '白色', value: '#ffffff' },
]
const {
  strokeWidth: strokeWidths,
  fontSize: fontSizes,
  brushWidth: brushWidths,
  blockSize: blockSizes,
} = annotationSizeSteps
const mosaicModes = [
  { label: '涂抹', value: 'brush' },
  { label: '框选', value: 'rectangle' },
] as const

const selectedColor = computed(() => color.value.toLowerCase())
const mosaicModeName = useId()
</script>

<template>
  <fieldset class="annotation-options" :disabled="disabled" aria-label="标注选项">
    <template v-if="tool === 'mosaic'">
      <div class="annotation-mode" role="radiogroup" aria-label="马赛克覆盖方式">
        <label v-for="mode in mosaicModes" :key="mode.value">
          <input
            v-model="mosaicMode"
            type="radio"
            :name="mosaicModeName"
            :value="mode.value"
            :disabled="selected && !drawingTool"
          />
          <span>{{ mode.label }}</span>
        </label>
      </div>
      <label v-if="mosaicMode === 'brush'" class="annotation-field">
        <span>笔刷粗细</span>
        <select v-model.number="brushWidth">
          <option v-for="size in brushWidths" :key="size" :value="size">{{ size }} px</option>
        </select>
      </label>
      <label class="annotation-field">
        <span>像素块大小</span>
        <select v-model.number="blockSize">
          <option v-for="size in blockSizes" :key="size" :value="size">{{ size }} px</option>
        </select>
      </label>
    </template>
    <template v-else>
      <div class="annotation-colors" role="group" aria-label="标注颜色">
        <button
          v-for="swatch in swatches"
          :key="swatch.value"
          type="button"
          class="annotation-swatch"
          :aria-label="swatch.label"
          :aria-pressed="selectedColor === swatch.value"
          :title="swatch.label"
          :style="{ '--swatch-color': swatch.value }"
          @click="color = swatch.value"
        />
        <input
          v-model="color"
          class="annotation-custom-color"
          type="color"
          aria-label="自定义颜色"
          title="自定义颜色"
        />
      </div>
      <template v-if="tool === 'text'">
        <label class="annotation-field">
          <span>字号</span>
          <select v-model.number="fontSize">
            <option v-for="size in fontSizes" :key="size" :value="size">{{ size }} px</option>
          </select>
        </label>
        <span class="annotation-hint">{{
          selected
            ? drawingTool
              ? '点击当前文字修改 · Enter 保存'
              : '双击改文字 · Enter 保存'
            : 'Enter 添加 · Shift+Enter 换行'
        }}</span>
      </template>
      <label v-else class="annotation-field">
        <span>线宽</span>
        <select v-model.number="strokeWidth">
          <option v-for="size in strokeWidths" :key="size" :value="size">{{ size }} px</option>
        </select>
      </label>
    </template>
    <span class="annotation-hint">
      {{
        tool === 'rectangle' || (tool === 'mosaic' && mosaicMode === 'rectangle')
          ? selected
            ? tool === 'rectangle'
              ? '滚轮调宽高 · Shift + 滚轮调线宽'
              : '滚轮调宽高 · Shift + 滚轮调像素块'
            : '拖出框后按住左键滚轮调宽高'
          : tool === 'arrow'
            ? '滚轮调箭头长度 · Shift + 滚轮调线宽'
            : tool === 'text'
              ? '滚轮调当前字号'
              : '滚轮缩放笔迹 · Shift + 滚轮调粗细'
      }}
    </span>
  </fieldset>
</template>

<style scoped>
.annotation-options {
  display: flex;
  width: 100%;
  min-width: 0;
  flex-wrap: wrap;
  gap: 6px 10px;
  align-items: center;
  margin: 0;
  padding: 5px 7px;
  border: 1px solid var(--paper-edge);
  border-radius: 7px;
  background: color-mix(in srgb, var(--bookmark) 28%, var(--paper-bright));
  color: var(--ink);
  box-shadow: inset 0 1px var(--paper-bright);
}

.annotation-options:disabled {
  opacity: 0.66;
}

.annotation-colors {
  display: flex;
  max-width: 100%;
  flex-wrap: wrap;
  gap: 1px;
  align-items: center;
}

.annotation-swatch {
  display: grid;
  width: 25px;
  height: 28px;
  padding: 0;
  place-items: center;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
}

.annotation-swatch::before {
  width: 16px;
  height: 16px;
  border: 1px solid #3f304744;
  border-radius: 50%;
  background: var(--swatch-color);
  content: '';
}

.annotation-swatch:hover:not(:disabled),
.annotation-swatch[aria-pressed='true'] {
  background: var(--paper-bright);
}

.annotation-swatch[aria-pressed='true'] {
  border-color: var(--primary-ink);
}

.annotation-custom-color {
  width: 28px;
  height: 28px;
  margin-inline-start: 3px;
  padding: 4px;
  border: 1px solid var(--paper-edge);
  border-radius: 6px;
  background: var(--paper-bright);
  cursor: pointer;
}

.annotation-custom-color::-webkit-color-swatch-wrapper {
  padding: 0;
}

.annotation-custom-color::-webkit-color-swatch {
  border: 1px solid #3f304744;
  border-radius: 3px;
}

.annotation-field {
  display: flex;
  gap: 5px;
  align-items: center;
  font-size: 12px;
  white-space: nowrap;
}

.annotation-field select {
  min-height: 28px;
  padding: 2px 4px;
  border: 1px solid var(--paper-edge);
  border-radius: 6px;
  background: var(--paper-bright);
  color: inherit;
  font: 12px var(--numbers);
}

.annotation-mode {
  display: flex;
  gap: 1px;
  padding: 2px;
  border: 1px solid var(--paper-edge);
  border-radius: 7px;
  background: var(--bookmark);
}

.annotation-mode label {
  position: relative;
}

.annotation-mode input {
  position: absolute;
  width: 1px;
  height: 1px;
  opacity: 0;
}

.annotation-mode span {
  display: grid;
  min-height: 24px;
  padding-inline: 9px;
  place-items: center;
  border-radius: 4px;
  cursor: pointer;
  font-size: 12px;
  white-space: nowrap;
}

.annotation-mode input:checked + span {
  background: var(--paper-bright);
  color: var(--primary-ink);
  font-weight: 650;
}

.annotation-mode input:focus-visible + span {
  outline: 2px solid var(--primary-ink);
  outline-offset: -2px;
}

.annotation-options :is(button, select, .annotation-custom-color):focus-visible {
  outline: 2px solid var(--primary-ink);
  outline-offset: 1px;
}

.annotation-custom-color:disabled,
.annotation-mode input:disabled + span {
  cursor: not-allowed;
}

.annotation-hint {
  color: var(--muted-ink);
  font-size: 11px;
}
</style>
