<script setup vapor lang="ts">
import type { ScrollAxis } from './captureMedia'
import ToolboxIcon from '../toolbox/ToolboxIcon.vue'

defineProps<{
  disabled: boolean
  recordingDisabled: boolean
  longshotUnavailable?: string
}>()

const emit = defineEmits<{ longshot: [axis: ScrollAxis]; record: [] }>()
</script>

<template>
  <div class="selection-actions" role="group" aria-label="使用当前选区">
    <button
      type="button"
      class="toolbox-button"
      :title="longshotUnavailable || '纵向长截图 · 使用当前选区'"
      :disabled="disabled || Boolean(longshotUnavailable)"
      @click="emit('longshot', 'vertical')"
    >
      <ToolboxIcon name="longshot" />长截图
    </button>
    <button
      type="button"
      class="toolbox-button is-icon is-horizontal"
      :title="longshotUnavailable || '横向长截图 · 使用当前选区'"
      :disabled="disabled || Boolean(longshotUnavailable)"
      aria-label="横向长截图"
      @click="emit('longshot', 'horizontal')"
    >
      <ToolboxIcon name="longshot" />
    </button>
    <button
      type="button"
      class="toolbox-button"
      title="录屏 · 仅画面 · 使用当前选区"
      :disabled="recordingDisabled"
      @click="emit('record')"
    >
      <ToolboxIcon name="video" />录屏
    </button>
  </div>
</template>

<style scoped>
.selection-actions {
  display: inline-flex;
  gap: 4px;
  align-items: center;
  padding-inline: 5px;
  border-inline: 1px solid var(--paper-edge);
  color: var(--muted-ink);
  font-size: 11px;
  white-space: nowrap;
}

.selection-actions .toolbox-button {
  min-height: 31px;
  padding-inline: 7px;
  font-size: 12px;
}

.is-horizontal svg {
  transform: rotate(90deg);
}
</style>
