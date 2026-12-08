<script setup vapor lang="ts">
import type { UpdateController } from '../update/useAppUpdate'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { computed, onMounted, onUnmounted, ref } from 'vue'
import AppUpdateShortcut from '../update/AppUpdateShortcut.vue'

defineProps<{ updater: UpdateController }>()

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
      <AppUpdateShortcut :controller="updater" />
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

.titlebar-control {
  display: inline-flex;
  width: 40px;
  min-height: 30px;
  align-items: center;
  justify-content: center;
  padding: 0;
  border: 1px solid transparent;
  border-radius: 7px;
  background: transparent;
  color: var(--ink);
}

.titlebar-control svg {
  width: 16px;
  height: 16px;
}

.titlebar-control:hover {
  background: var(--bookmark);
}

.titlebar-close:hover {
  background: #f8dce3;
  color: #96334d;
}
</style>
