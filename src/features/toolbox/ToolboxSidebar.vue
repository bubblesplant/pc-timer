<script setup vapor lang="ts">
import type { ToolboxPage } from './toolboxApi'
import { onMounted, onUnmounted, shallowRef, useTemplateRef, watch } from 'vue'
import ToolboxIcon from './ToolboxIcon.vue'

const props = defineProps<{
  page: ToolboxPage
  desktop: boolean
  running: boolean
  mouseMacroActive: boolean
}>()
const emit = defineEmits<{ change: [page: ToolboxPage] }>()

const tools = [
  { page: 'clock', label: '时区时钟' },
  { page: 'clicker', label: '鼠标连点' },
  { page: 'capture', label: '截图录屏' },
  { page: 'pin', label: '贴图与拼图' },
  { page: 'translate', label: '翻译' },
] as const

const sidebar = useTemplateRef<HTMLElement>('sidebar')
const indicator = shallowRef<{ top: number; height: number; animated: boolean }>()
let resizeObserver: ResizeObserver | undefined

function syncIndicator(animated = false) {
  const container = sidebar.value
  if (!container) return
  const current = container.querySelector<HTMLButtonElement>(
    '.toolbox-nav button[aria-current="page"]',
  )
  if (!current) return

  const { top: buttonTop, height } = current.getBoundingClientRect()
  const top =
    buttonTop - container.getBoundingClientRect().top - container.clientTop + container.scrollTop
  if (indicator.value?.top === top && indicator.value.height === height) return
  indicator.value = { top, height, animated }
}

watch(
  () => props.page,
  () => syncIndicator(true),
  { flush: 'post' },
)

onMounted(() => {
  const container = sidebar.value
  if (!container) return
  syncIndicator()
  resizeObserver = new ResizeObserver(() => syncIndicator())
  resizeObserver.observe(container)
  for (const nav of container.querySelectorAll('.toolbox-nav')) resizeObserver.observe(nav)
})

onUnmounted(() => resizeObserver?.disconnect())
</script>

<template>
  <aside ref="sidebar" class="toolbox-sidebar" :class="{ 'has-nav-indicator': indicator }">
    <div class="toolbox-brand" :data-tauri-drag-region="desktop ? 'deep' : undefined">
      <img src="/app-icon.png" width="23" height="23" alt="" draggable="false" />
      <span class="toolbox-brand-name">泡泡桌面工具</span>
    </div>
    <span
      v-if="indicator"
      class="toolbox-nav-indicator"
      :class="{ 'is-sliding': indicator.animated }"
      :style="{ height: `${indicator.height}px`, transform: `translateY(${indicator.top}px)` }"
      aria-hidden="true"
    />
    <nav class="toolbox-nav" aria-label="工具导航">
      <p class="toolbox-nav-heading" aria-hidden="true">工具</p>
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
