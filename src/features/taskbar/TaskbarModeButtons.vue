<script setup vapor lang="ts">
import type { CompactMode } from './useTaskbarClock'
import { useTemplateRef } from 'vue'

defineProps<{
  desktop: boolean
  ready: boolean
  busy: boolean
}>()

const emit = defineEmits<{
  select: [mode: CompactMode]
}>()

const transparentButton = useTemplateRef<HTMLButtonElement>('transparent-button')
const coverButton = useTemplateRef<HTMLButtonElement>('cover-button')

function modeButton(mode: CompactMode) {
  return mode === 'cover' ? coverButton.value : transparentButton.value
}

function isButtonFocused(mode: CompactMode) {
  const button = modeButton(mode)
  return button !== null && document.activeElement === button
}

function focusButton(mode: CompactMode) {
  modeButton(mode)?.focus({ preventScroll: true })
}

defineExpose({ isButtonFocused, focusButton })
</script>

<template>
  <div class="clock-actions">
    <button
      ref="cover-button"
      type="button"
      class="collapse-button"
      :disabled="!ready || busy"
      :title="desktop ? '在原时钟那一格显示大字时间' : '覆盖原时钟仅在桌面版可用'"
      @click="emit('select', 'cover')"
    >
      <svg viewBox="0 0 24 24" fill="none" aria-hidden="true">
        <path d="M3 5h18v14H3zM3 14h18m-6 2.5h3" />
      </svg>
      覆盖原时钟
    </button>
    <button
      ref="transparent-button"
      type="button"
      class="compact-alternative"
      :disabled="!ready || busy"
      :title="desktop ? '背景透明，默认贴在任务栏旁，按住小钟可拖动' : '透明小钟仅在桌面版可用'"
      @click="emit('select', 'transparent')"
    >
      透明小钟（不覆盖）
    </button>
  </div>
</template>

<style scoped>
.clock-actions {
  display: grid;
  flex: none;
  justify-items: end;
  gap: 3px;
}

.compact-alternative {
  padding: 2px 5px;
  border: 0;
  color: var(--muted);
  background: transparent;
  font-size: 11px;
  text-decoration: underline;
  text-underline-offset: 2px;
}

.compact-alternative:hover:not(:disabled) {
  color: var(--blue);
}

.collapse-button {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 6px;
  padding: 7px 10px;
  font-size: 13px;
  font-weight: 650;
  border-radius: 8px;
  white-space: nowrap;
  border: 1px solid var(--paper-edge);
  color: var(--primary-ink);
  background: var(--paper-bright);
}

.collapse-button:hover:not(:disabled) {
  background: var(--hover-surface);
}
</style>
