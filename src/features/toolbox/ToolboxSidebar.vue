<script setup vapor lang="ts">
import type { ToolboxPage } from './toolboxApi'
import ToolboxIcon from './ToolboxIcon.vue'

defineProps<{ page: ToolboxPage; running: boolean; mouseMacroActive: boolean }>()
const emit = defineEmits<{ change: [page: ToolboxPage] }>()

const tools = [
  { page: 'clock', label: '时区时钟' },
  { page: 'clicker', label: '鼠标连点' },
  { page: 'capture', label: '截图录屏' },
  { page: 'pin', label: '贴图与拼图' },
  { page: 'translate', label: '翻译' },
] as const
</script>

<template>
  <aside class="toolbox-sidebar">
    <div class="toolbox-brand">
      <img src="/app-icon.png" width="40" height="40" alt="" />
      <div class="toolbox-brand-copy">
        <strong>泡泡桌面工具</strong>
        <span>Bubbles PC</span>
      </div>
    </div>
    <nav class="toolbox-nav" aria-label="工具导航">
      <button
        v-for="tool in tools"
        :key="tool.page"
        type="button"
        :aria-current="page === tool.page ? 'page' : undefined"
        :aria-label="tool.label"
        :title="tool.label"
        @click="emit('change', tool.page)"
      >
        <ToolboxIcon :name="tool.page" />
        <span class="toolbox-nav-label">{{ tool.label }}</span>
        <span
          v-if="tool.page === 'clicker' && (running || mouseMacroActive)"
          class="toolbox-nav-running"
          :title="running ? '连点运行中' : '鼠标录制或播放进行中'"
        />
      </button>
    </nav>
    <nav class="toolbox-nav toolbox-settings-link" aria-label="设置入口">
      <button
        type="button"
        :aria-current="page === 'settings' ? 'page' : undefined"
        aria-label="设置"
        title="设置"
        @click="emit('change', 'settings')"
      >
        <ToolboxIcon name="settings" />
        <span class="toolbox-nav-label">设置</span>
      </button>
    </nav>
  </aside>
</template>
