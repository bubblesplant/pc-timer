<script setup vapor lang="ts">
import { getCurrentWindow } from '@tauri-apps/api/window'
import { computed, onMounted, onUnmounted, ref } from 'vue'

defineProps<{ updateLabel: string; updateTitle: string; opensUpdateDialog: boolean }>()
const emit = defineEmits<{ showUpdate: [] }>()

const appWindow = getCurrentWindow()
const maximized = ref(false)
const maximizeLabel = computed(() => (maximized.value ? '还原' : '最大化'))

async function refreshMaximized() {
  try {
    maximized.value = await appWindow.isMaximized()
  } catch (failure) {
    console.error('无法读取窗口状态。', failure)
  }
}

async function runWindowAction(action: 'minimize' | 'toggleMaximize' | 'close') {
  try {
    await appWindow[action]()
    if (action === 'toggleMaximize') void refreshMaximized()
  } catch (failure) {
    console.error('无法操作窗口。', failure)
  }
}

onMounted(() => {
  void refreshMaximized()
  window.addEventListener('resize', refreshMaximized)
})

onUnmounted(() => window.removeEventListener('resize', refreshMaximized))
</script>

<template>
  <div class="toolbox-titlebar">
    <div class="titlebar-drag" data-tauri-drag-region aria-hidden="true"></div>
    <div class="titlebar-controls" role="group" aria-label="窗口操作">
      <button
        type="button"
        class="titlebar-update"
        :class="{ 'has-update': opensUpdateDialog }"
        :aria-haspopup="opensUpdateDialog ? 'dialog' : undefined"
        :title="updateTitle"
        @click="emit('showUpdate')"
      >
        <svg viewBox="0 0 24 24" fill="none" aria-hidden="true">
          <path d="M7 10l5-5 5 5m-5-5v11m-6 3h12" />
        </svg>
        {{ updateLabel }}
      </button>
      <button
        type="button"
        class="titlebar-control"
        aria-label="最小化"
        title="最小化"
        @click="runWindowAction('minimize')"
      >
        <svg viewBox="0 0 24 24" fill="none" aria-hidden="true">
          <path d="M6 12h12" />
        </svg>
      </button>
      <button
        type="button"
        class="titlebar-control"
        :aria-label="maximizeLabel"
        :title="maximizeLabel"
        @click="runWindowAction('toggleMaximize')"
      >
        <svg viewBox="0 0 24 24" fill="none" aria-hidden="true">
          <path v-if="maximized" d="M8 6V4h12v12h-2M4 8h12v12H4z" />
          <rect v-else x="6" y="6" width="12" height="12" rx="1" />
        </svg>
      </button>
      <button
        type="button"
        class="titlebar-control titlebar-close"
        aria-label="关闭"
        title="关闭（隐藏到托盘）"
        @click="runWindowAction('close')"
      >
        <svg viewBox="0 0 24 24" fill="none" aria-hidden="true">
          <path d="m7 7 10 10M17 7 7 17" />
        </svg>
      </button>
    </div>
  </div>
</template>

<style scoped>
.toolbox-titlebar {
  display: flex;
  min-height: 38px;
  grid-column: 1 / -1;
  padding-inline-end: 6px;
  user-select: none;
}

.titlebar-drag {
  min-width: 0;
  flex: 1;
}

.titlebar-controls {
  display: flex;
  flex: none;
  gap: 2px;
  align-items: center;
}

.titlebar-control,
.titlebar-update {
  display: inline-flex;
  min-height: 30px;
  align-items: center;
  justify-content: center;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 7px;
  background: transparent;
  color: var(--ink);
}

.titlebar-control {
  width: 40px;
}

.titlebar-control svg,
.titlebar-update svg {
  width: 16px;
  height: 16px;
}

.titlebar-update {
  gap: 5px;
  margin-inline-end: 7px;
  padding-inline: 9px;
  color: var(--primary-ink);
  font-size: 12px;
  font-weight: 700;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.titlebar-update.has-update {
  border-color: #e6cde9;
  background: #f6e7f7;
}

.titlebar-control:hover,
.titlebar-update:hover {
  background: var(--bookmark);
}

.titlebar-close:hover {
  background: #f8dce3;
  color: #96334d;
}
</style>
