<script setup vapor lang="ts">
import type { useAutoClicker } from './useAutoClicker'
import { computed, nextTick, ref, useTemplateRef } from 'vue'
import { buttons } from './autoClickerSettings'
import AutoClickerSettings from './AutoClickerSettings.vue'

const props = defineProps<{
  desktop: boolean
  controller: ReturnType<typeof useAutoClicker>
  mouseMacroActive: boolean
}>()
const emit = defineEmits<{ shortcuts: [] }>()
const expanded = ref(true)
const disclosure = useTemplateRef<HTMLButtonElement>('disclosure')
const stopButton = useTemplateRef<HTMLButtonElement>('stop-button')
const startButton = useTemplateRef<HTMLButtonElement>('start-button')
const {
  draft,
  settings,
  ready,
  running,
  dirty,
  shortcutRegistered,
  connecting,
  connectionError,
  error,
  pending,
  stopping,
  canEdit,
  canStart,
  canSave,
  canStop,
  connect,
  save,
  start,
  stop,
} = props.controller

const status = computed(() => {
  if (!props.desktop) return '仅桌面版'
  if (connectionError.value) return '连接失败'
  if (!ready.value) return '读取中'
  if (running.value) return '运行中'
  if (!shortcutRegistered.value) return '未绑定'
  return '已停止'
})

async function changeRunning(next: boolean) {
  const control = next ? startButton.value : stopButton.value
  const restoreFocus = control !== null && document.activeElement === control
  await (next ? start() : stop())
  if (restoreFocus) {
    await nextTick()
    if (document.activeElement === document.body) {
      const fallback = expanded.value ? startButton.value : disclosure.value
      const nextControl = running.value ? stopButton.value : fallback
      nextControl?.focus({ preventScroll: true })
    }
  }
}
</script>

<template>
  <section class="clicker-panel" aria-labelledby="auto-clicker-heading" :data-running="running">
    <div class="clicker-bar">
      <h2 class="clicker-heading">
        <button
          ref="disclosure"
          type="button"
          class="clicker-toggle"
          aria-controls="auto-clicker-details"
          :aria-expanded="expanded"
          @click="expanded = !expanded"
        >
          <span class="clicker-icon">
            <svg viewBox="0 0 24 24" fill="none" aria-hidden="true">
              <rect x="6" y="3" width="12" height="18" rx="6" />
              <path d="M12 6v4" />
            </svg>
          </span>
          <span class="clicker-description">
            <span id="auto-clicker-heading">鼠标连点</span>
            <span class="clicker-summary">
              <span>{{ buttons[settings.button] }} {{ settings.intervalMs }} 毫秒</span>
              <kbd>{{ settings.shortcut }}</kbd>
            </span>
          </span>
          <span class="clicker-state">{{ status }}</span>
          <svg class="clicker-chevron" viewBox="0 0 24 24" fill="none" aria-hidden="true">
            <path d="m6 9 6 6 6-6" />
          </svg>
        </button>
      </h2>
      <button
        v-if="running"
        ref="stop-button"
        class="clicker-stop"
        type="button"
        :disabled="!canStop"
        @click="changeRunning(false)"
      >
        {{ stopping ? '停止中…' : '停止' }}
      </button>
      <span class="clicker-live" role="status">{{ status }}</span>
    </div>

    <div v-if="error" class="clicker-alert">
      <p role="alert">{{ error }}</p>
      <button v-if="connectionError" type="button" :disabled="connecting" @click="connect">
        {{ connecting ? '重试中…' : '重试' }}
      </button>
    </div>

    <div id="auto-clicker-details" class="clicker-details" :hidden="!expanded">
      <AutoClickerSettings
        v-model:button="draft.button"
        v-model:interval="draft.interval"
        :disabled="!canEdit"
      />
      <button
        type="button"
        class="toolbox-button clicker-shortcuts-link"
        @click="emit('shortcuts')"
      >
        到设置修改全局快捷键
      </button>
      <p class="clicker-help">
        {{
          !desktop
            ? '网页预览不支持鼠标连点，请打开 Windows 桌面版。'
            : running
              ? '按全局快捷键或「停止」结束连点。'
              : mouseMacroActive
                ? '停止鼠标录制或播放后可开始连点。'
                : dirty
                  ? '先保存修改。已绑定的快捷键只使用保存过的设置。'
                  : '开始后有至少 1 秒移动鼠标，随后会在指针位置连点。'
        }}
      </p>
      <div v-if="!running" class="clicker-actions">
        <button type="button" :disabled="!canSave" @click="save">
          {{ pending === 'save' ? '保存中…' : '保存设置' }}
        </button>
        <button
          ref="start-button"
          class="clicker-start"
          type="button"
          :disabled="!canStart || mouseMacroActive"
          @click="changeRunning(true)"
        >
          {{ pending === 'start' ? '启动中…' : '开始连点' }}
        </button>
      </div>
    </div>
  </section>
</template>

<style scoped>
.clicker-panel {
  margin-top: 12px;
  border: 1px solid var(--line);
  border-radius: 12px;
  background: var(--paper-bright);
}

.clicker-bar,
.clicker-toggle,
.clicker-description,
.clicker-summary,
.clicker-alert,
.clicker-actions {
  display: flex;
  align-items: center;
}

.clicker-heading {
  flex: 1;
  min-width: 0;
  font-size: inherit;
}

.clicker-toggle {
  width: 100%;
  min-height: 48px;
  gap: 8px;
  padding: 8px 10px;
  border: 0;
  border-radius: 11px;
  background: transparent;
  color: inherit;
  text-align: left;
}

.clicker-toggle:hover {
  background: var(--hover-surface);
}

.clicker-icon {
  display: grid;
  flex: none;
  width: 26px;
  height: 26px;
  place-items: center;
  border-radius: 7px;
  background: var(--bookmark);
  color: var(--blue);
}

.clicker-description {
  flex: 1;
  flex-wrap: wrap;
  min-width: 0;
  gap: 1px 8px;
  font-size: 14px;
  font-weight: 700;
}

.clicker-summary {
  flex-wrap: wrap;
  min-width: 0;
  gap: 1px 7px;
  color: var(--muted);
  font-family: var(--numbers);
  font-size: 12px;
  font-weight: 400;
  font-variant-numeric: tabular-nums;
}

.clicker-summary kbd {
  font: inherit;
  overflow-wrap: anywhere;
}

.clicker-state {
  flex: none;
  padding: 2px 7px;
  border-radius: 5px;
  background: var(--paper-recessed);
  color: var(--muted-ink);
  font-size: 11px;
  font-weight: 650;
  white-space: nowrap;
}

[data-running='true'] .clicker-icon,
[data-running='true'] .clicker-state {
  background: var(--success-surface);
  color: var(--success-ink);
}

.clicker-chevron {
  width: 14px;
  height: 14px;
  color: var(--muted);
}

[aria-expanded='true'] .clicker-chevron {
  transform: rotate(180deg);
}

.clicker-live {
  position: absolute;
  overflow: hidden;
  width: 1px;
  height: 1px;
  clip-path: inset(50%);
  white-space: nowrap;
}

.clicker-details {
  padding: 11px 12px 12px;
  border-top: 1px solid var(--line);
}

.clicker-help {
  margin-top: 9px;
  color: var(--muted);
  font-size: 12px;
}

.clicker-shortcuts-link {
  margin-top: 10px;
}

.clicker-alert {
  justify-content: space-between;
  gap: 8px;
  margin: 0 10px 8px;
  padding: 6px 8px;
  border-left: 2px solid var(--warning-edge);
  border-radius: 4px;
  background: var(--warning-surface);
  color: var(--warning-ink);
  font-size: 12px;
  overflow-wrap: anywhere;
}

.clicker-actions {
  justify-content: end;
  gap: 7px;
  margin-top: 10px;
}

.clicker-stop,
.clicker-alert button,
.clicker-actions button {
  flex: none;
  min-height: 32px;
  padding: 3px 9px;
  border: 1px solid var(--paper-edge);
  border-radius: 7px;
  background: var(--paper);
  color: var(--blue);
  font-size: 12px;
  font-weight: 700;
  white-space: nowrap;
}

.clicker-actions button:hover:not(:disabled),
.clicker-alert button:hover:not(:disabled) {
  background: var(--hover-surface);
}

.clicker-actions .clicker-start {
  border-color: var(--accent-fill);
  background: var(--accent-fill);
  color: var(--accent-contrast);
}

.clicker-actions .clicker-start:hover:not(:disabled) {
  background: var(--accent-hover);
}

.clicker-stop {
  margin-right: 9px;
  border-color: var(--success-ink);
  background: var(--success-ink);
  color: var(--success-contrast);
}

.clicker-stop:hover:not(:disabled) {
  background: color-mix(in srgb, var(--success-ink), var(--ink) 23%);
}
</style>
