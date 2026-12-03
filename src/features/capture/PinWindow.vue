<script setup vapor lang="ts">
import type { ImageRef, JobSnapshot } from '../toolbox/toolboxApi'
import { computed, onMounted, onUnmounted, ref, shallowRef } from 'vue'
import { readImageUrl, toolboxError, toolboxRequest } from '../toolbox/toolboxApi'
import { useImageJob } from './useImageJob'
import { usePngPreview } from './usePngPreview'

type OutputAction = 'copyImage' | 'saveImage'
type PinMenuAction = OutputAction | 'copyAndClose' | 'close'

interface PinState {
  revision: number
  locked: boolean
}

const props = defineProps<{ pinId: string }>()
const imageRef = shallowRef<ImageRef | null>(null)
const pixelRatio = ref(window.devicePixelRatio)
const imageStyle = computed(() => {
  const current = imageRef.value
  if (!current) return
  return {
    width: `${current.widthPx / pixelRatio.value}px`,
    height: `${current.heightPx / pixelRatio.value}px`,
  }
})
const pinState = shallowRef<PinState | null>(null)
const { url: image, replace: replaceImage } = usePngPreview()
const job = useImageJob()
const { pending: outputPending } = job
const error = ref('')
const notice = ref('')
const closing = ref(false)
const menuOpen = ref(false)
let mounted = false
let noticeTimer: number | undefined

function acceptPinState(state: PinState) {
  if (!pinState.value || state.revision > pinState.value.revision) {
    pinState.value = { revision: state.revision, locked: state.locked }
  }
}

function showNotice(message: string) {
  window.clearTimeout(noticeTimer)
  notice.value = message
  noticeTimer = window.setTimeout(() => {
    notice.value = ''
  }, 1_800)
}

async function openPin() {
  try {
    const pin = await toolboxRequest<PinState & { pinId: string; image: ImageRef }>('pin_get', {
      pinId: props.pinId,
    })
    if (!mounted) return
    acceptPinState(pin)
    imageRef.value = pin.image
    const url = await readImageUrl(pin.image, 'full')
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

async function output(action: OutputAction, closeAfterCopy = false) {
  const current = imageRef.value
  if (!current || outputPending.value || closing.value) return
  error.value = ''
  notice.value = ''
  window.clearTimeout(noticeTimer)
  try {
    const result = await job.run(() =>
      toolboxRequest<JobSnapshot<{ action: OutputAction; format: string }>>('image_output', {
        image: current,
        action,
        options: { format: 'png' },
      }),
    )
    if (!mounted || !result) return
    if (result.state === 'failed') throw result.error
    if (result.state === 'succeeded') {
      if (action === 'copyImage' && closeAfterCopy) await closePin()
      else showNotice(action === 'copyImage' ? '已复制图片。' : '已保存 PNG。')
    }
  } catch (failure) {
    if (mounted) error.value = toolboxError(failure, '无法输出贴图，请重试。')
  }
}

async function openMenu(nearCursor: boolean) {
  if (closing.value || menuOpen.value || outputPending.value) return
  menuOpen.value = true
  try {
    const result = await toolboxRequest<PinState & { action: PinMenuAction | null }>('pin_menu', {
      nearCursor,
    })
    if (!mounted) return
    const previous = pinState.value?.locked
    acceptPinState(result)
    if (previous !== undefined && pinState.value?.locked !== previous) {
      error.value = ''
      showNotice(pinState.value?.locked ? '贴图已锁定。' : '贴图已解除锁定。')
    }
    const { action } = result
    if (action === 'close') void closePin()
    else if (action === 'copyAndClose') void output('copyImage', true)
    else if (action) void output(action)
  } catch (failure) {
    if (mounted) error.value = toolboxError(failure, '无法打开贴图菜单。')
  } finally {
    if (mounted) menuOpen.value = false
  }
}

function handleContextMenu(event: MouseEvent) {
  event.preventDefault()
  void openMenu(event.button === 2)
}

function handleKey(event: KeyboardEvent) {
  if (event.key === 'Escape' && !menuOpen.value) {
    event.preventDefault()
    if (pinState.value?.locked === false) void closePin()
  } else if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) {
    event.preventDefault()
    if (!event.repeat) void openMenu(false)
  }
}

function syncPixelRatio() {
  pixelRatio.value = window.devicePixelRatio
}

onMounted(() => {
  mounted = true
  window.addEventListener('keydown', handleKey)
  window.addEventListener('resize', syncPixelRatio)
  void openPin()
})

onUnmounted(() => {
  mounted = false
  window.clearTimeout(noticeTimer)
  window.removeEventListener('keydown', handleKey)
  window.removeEventListener('resize', syncPixelRatio)
})
</script>

<template>
  <main
    class="pin-window"
    aria-label="桌面贴图"
    :data-tauri-drag-region="pinState?.locked === false ? 'deep' : 'false'"
    @contextmenu="handleContextMenu"
  >
    <img v-if="image" :src="image" :style="imageStyle" alt="置顶截图" draggable="false" />
    <p v-if="error" class="pin-message" role="alert">{{ error }}</p>
    <p v-else-if="notice" class="pin-message" role="status">{{ notice }}</p>
    <p v-else-if="!image" class="pin-message" role="status">正在打开贴图…</p>
  </main>
</template>

<style scoped>
.pin-window {
  position: fixed;
  inset: 0;
  display: grid;
  grid-template: minmax(0, 1fr) / minmax(0, 1fr);
  place-items: center;
  overflow: hidden;
  user-select: none;
}

.pin-window img {
  max-width: 100%;
  max-height: 100%;
  object-fit: contain;
  filter: drop-shadow(0 0 1px #2e213a80) drop-shadow(0 4px 6px #26183070);
}

.pin-message {
  position: absolute;
  right: min(26px, 8%);
  bottom: min(26px, 8%);
  left: min(26px, 8%);
  padding: 5px;
  border-radius: 6px;
  background: var(--paper-bright);
  font-size: 12px;
  text-align: center;
  pointer-events: none;
}
</style>
