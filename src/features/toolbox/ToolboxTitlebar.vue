<script setup vapor lang="ts">
import type { UpdateController } from '../update/useAppUpdate'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { computed, onMounted, onUnmounted, ref } from 'vue'
import AppUpdateShortcut from '../update/AppUpdateShortcut.vue'

const props = defineProps<{ title: string; desktop: boolean; updater: UpdateController }>()

const appWindow = props.desktop ? getCurrentWindow() : undefined
const maximized = ref(false)
const maximizeLabel = computed(() => (maximized.value ? '还原' : '最大化'))

async function refreshMaximized() {
  if (!appWindow) return
  try {
    maximized.value = await appWindow.isMaximized()
  } catch (failure) {
    console.error('无法读取窗口状态。', failure)
  }
}

async function runWindowAction(action: 'minimize' | 'toggleMaximize' | 'close') {
  if (!appWindow) return
  try {
    await appWindow[action]()
    if (action === 'toggleMaximize') void refreshMaximized()
  } catch (failure) {
    console.error('无法操作窗口。', failure)
  }
}

onMounted(() => {
  if (!appWindow) return
  void refreshMaximized()
  window.addEventListener('resize', refreshMaximized)
})

onUnmounted(() => window.removeEventListener('resize', refreshMaximized))
</script>

<template>
  <header class="toolbox-titlebar" :data-tauri-drag-region="desktop ? 'deep' : undefined">
    <h1>{{ title }}</h1>
    <AppUpdateShortcut
      v-if="desktop"
      :controller="updater"
      class="titlebar-update"
      data-tauri-drag-region="false"
    />
    <div
      v-if="desktop"
      class="titlebar-controls"
      role="group"
      aria-label="窗口操作"
      data-tauri-drag-region="false"
    >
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
  </header>
</template>

<style scoped>
.toolbox-titlebar {
  position: relative;
  z-index: 1;
  display: grid;
  min-height: var(--toolbox-header-height);
  flex: none;
  grid-template-columns: minmax(0, 1fr) auto auto;
  column-gap: 8px;
  align-items: center;
  margin-block-end: 14px;
  padding-inline-start: var(--workspace-gutter);
  user-select: none;
}

.toolbox-titlebar h1 {
  grid-area: 1 / 1;
  overflow: hidden;
  font-size: 15px;
  font-weight: 600;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.titlebar-update {
  grid-area: 1 / 2;
}

.titlebar-controls {
  display: flex;
  grid-area: 1 / 3;
}

.titlebar-control {
  display: inline-flex;
  width: 46px;
  height: var(--toolbox-header-height);
  align-items: center;
  justify-content: center;
  padding: 0;
  border: 0;
  background: transparent;
  color: var(--toolbox-ink);
}

.titlebar-control svg {
  width: 17px;
  height: 17px;
}

.titlebar-control:hover {
  background: var(--toolbox-divider);
}

.titlebar-control:focus-visible {
  outline-offset: -3px;
}

.titlebar-close:hover {
  background: var(--warning-surface);
  color: var(--warning-ink);
}

@media (max-width: 470px) {
  .toolbox-titlebar {
    grid-template-columns: minmax(0, 1fr) auto;
  }

  .titlebar-update {
    grid-area: 2 / 1 / auto / -1;
    justify-self: end;
    margin-inline-end: 10px;
  }

  .titlebar-controls {
    grid-area: 1 / 2;
  }
}
</style>
