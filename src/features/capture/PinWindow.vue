<script setup vapor lang="ts">
import type { ImageRef } from '../toolbox/toolboxApi'
import { onMounted, onUnmounted, ref } from 'vue'
import { readImageUrl, toolboxError, toolboxRequest } from '../toolbox/toolboxApi'
import ToolboxIcon from '../toolbox/ToolboxIcon.vue'
import { usePngPreview } from './usePngPreview'

const props = defineProps<{ pinId: string }>()
const { url: image, replace: replaceImage } = usePngPreview()
const error = ref('')
const closing = ref(false)
let mounted = false

async function openPin() {
  try {
    const pin = await toolboxRequest<{ pinId: string; revision: number; image: ImageRef }>(
      'pin_get',
      { pinId: props.pinId },
    )
    if (!mounted) return
    const url = await readImageUrl(pin.image, 'preview', 1920)
    replaceImage(url, mounted)
  } catch (failure) {
    if (mounted) error.value = toolboxError(failure, '这张贴图已不可用。')
  }
}

async function closePin() {
  if (closing.value) return
  closing.value = true
  try {
    await toolboxRequest<{ closed: boolean }>('pin_close', { pinId: props.pinId })
  } catch (failure) {
    if (mounted) {
      error.value = toolboxError(failure, '无法关闭贴图。')
      closing.value = false
    }
  }
}

function handleKey(event: KeyboardEvent) {
  if (event.key === 'Escape') void closePin()
}

onMounted(() => {
  mounted = true
  window.addEventListener('keydown', handleKey)
  void openPin()
})

onUnmounted(() => {
  mounted = false
  window.removeEventListener('keydown', handleKey)
})
</script>

<template>
  <main class="pin-window" aria-label="桌面贴图" data-tauri-drag-region>
    <img v-if="image" :src="image" alt="置顶截图" draggable="false" data-tauri-drag-region />
    <p v-if="error" class="pin-message" role="alert">{{ error }}</p>
    <p v-else-if="!image" class="pin-message" role="status" data-tauri-drag-region>正在打开贴图…</p>
    <button
      type="button"
      class="toolbox-button is-icon pin-close"
      title="关闭贴图"
      aria-label="关闭贴图"
      :disabled="closing"
      @click="closePin"
    >
      <ToolboxIcon name="close" />
    </button>
  </main>
</template>

<style scoped>
.pin-window {
  position: fixed;
  inset: 0;
  display: grid;
  place-items: center;
  overflow: hidden;
  background: #292239;
  user-select: none;
}

.pin-window img {
  width: 100%;
  height: 100%;
  object-fit: contain;
}

.pin-message {
  position: absolute;
  right: 8px;
  bottom: 8px;
  left: 8px;
  padding: 5px;
  border-radius: 6px;
  background: var(--paper-bright);
  font-size: 12px;
  text-align: center;
}

.pin-close {
  position: absolute;
  top: 5px;
  right: 5px;
  min-width: 26px;
  min-height: 26px;
  padding: 2px;
  box-shadow: 0 1px 6px #180e2370;
}
</style>
