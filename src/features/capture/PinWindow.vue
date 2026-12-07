<script setup vapor lang="ts">
import type { JobSnapshot } from '../toolbox/toolboxApi'
import type { PinTextSource } from './usePinText'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { computed, onMounted, onUnmounted, ref, shallowRef } from 'vue'
import { readImageUrl, toolboxError, toolboxRequest } from '../toolbox/toolboxApi'
import PinTextLayer from './PinTextLayer.vue'
import { useImageJob } from './useImageJob'
import { usePinText } from './usePinText'
import { usePngPreview } from './usePngPreview'

type OutputAction = 'copyImage' | 'saveImage'
type PinMenuAction =
  | OutputAction
  | 'copyAndClose'
  | 'toggleText'
  | 'copySelectedText'
  | 'copyAllText'
  | 'close'

interface PinState {
  revision: number
  locked: boolean
}

const props = defineProps<{ pinId: string }>()
const pinWindow = getCurrentWindow()
const pinDetails = shallowRef<(PinState & PinTextSource) | null>(null)
const imageRef = computed(() => pinDetails.value?.image)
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

const {
  document: textDocument,
  selectable: textSelectable,
  selection: textSelection,
  selectedText,
  recognizing: textRecognizing,
  copying: textCopying,
  progress: textProgress,
  failure: textFailure,
  unavailable: textUnavailable,
  prepare: prepareText,
  retry: retryText,
  copy: copyText,
  cancelCopy: cancelTextCopy,
  toggleSelectable: toggleText,
  selectAll: selectAllText,
} = usePinText({
  source: () => pinDetails.value,
  clearMessages,
  notice: showNotice,
  error: (message) => {
    error.value = message
  },
})

function acceptPinState(state: PinState) {
  if (!pinState.value || state.revision > pinState.value.revision) {
    pinState.value = { revision: state.revision, locked: state.locked }
  }
}

function clearMessages() {
  error.value = ''
  notice.value = ''
  window.clearTimeout(noticeTimer)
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
    const pin = await toolboxRequest<PinState & PinTextSource>('pin_get', {
      pinId: props.pinId,
    })
    if (!mounted) return
    acceptPinState(pin)
    pinDetails.value = pin
    prepareText()
    const url = await readImageUrl(pin.image, 'full')
    replaceImage(url, mounted)
  } catch (failure) {
    if (mounted) error.value = toolboxError(failure, '这张贴图已不可用。')
  }
}

async function closePin() {
  if (closing.value) return
  closing.value = true
  cancelTextCopy()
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
  if (!current || outputPending.value || textCopying.value || closing.value) return
  clearMessages()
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

function requestTextCopy(scope: 'selection' | 'all') {
  if (!outputPending.value && !closing.value) void copyText(scope)
}

async function openMenu(nearCursor: boolean) {
  if (closing.value || menuOpen.value || outputPending.value) return
  menuOpen.value = true
  try {
    const result = await toolboxRequest<PinState & { action: PinMenuAction | null }>('pin_menu', {
      nearCursor,
      textSelectable: textSelectable.value,
      hasTextSelection: Boolean(selectedText.value),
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
    else if (action === 'toggleText') toggleText()
    else if (action === 'copySelectedText') requestTextCopy('selection')
    else if (action === 'copyAllText') requestTextCopy('all')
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

function startMove(event: PointerEvent) {
  if (event.defaultPrevented || !event.isPrimary || event.button !== 0 || closing.value) return
  const target = event.target instanceof Element ? event.target : null
  if (target?.closest('.pin-retry')) return
  if (!event.altKey) {
    textSelection.value = null
    if (textSelectable.value && textRecognizing.value && target?.closest('.pin-surface')) return
  }
  if (pinState.value?.locked !== false) return
  event.preventDefault()
  void pinWindow.startDragging().catch((failure: unknown) => {
    if (mounted) error.value = toolboxError(failure, '无法移动贴图。')
  })
}

function handleKey(event: KeyboardEvent) {
  if (event.defaultPrevented || event.isComposing) return
  if (menuOpen.value || closing.value) return
  if (event.key === 'Escape') {
    event.preventDefault()
    if (event.repeat) return
    if (textCopying.value && textRecognizing.value) cancelTextCopy()
    else if (textSelection.value) textSelection.value = null
    else if (pinState.value?.locked === false) void closePin()
  } else if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) {
    event.preventDefault()
    if (!event.repeat) void openMenu(false)
  } else if (!event.altKey && !event.metaKey) {
    const key = event.key.toLowerCase()
    if (key === 'c' && event.shiftKey && !event.ctrlKey) {
      event.preventDefault()
      if (!event.repeat) requestTextCopy('all')
    } else if (key === 'c' && event.ctrlKey && !event.shiftKey) {
      event.preventDefault()
      if (!event.repeat) {
        if (selectedText.value) requestTextCopy('selection')
        else if (textSelectable.value && textRecognizing.value)
          showNotice('正在识别文字，稍后可拖选。')
        else void output('copyImage')
      }
    } else if (key === 'a' && event.ctrlKey && !event.shiftKey && textSelectable.value) {
      event.preventDefault()
      if (!event.repeat) selectAllText()
    } else if (key === 'e' && !event.ctrlKey && !event.shiftKey) {
      event.preventDefault()
      if (!event.repeat) toggleText()
    }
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
    :class="{ 'pin-movable': pinState?.locked === false }"
    @contextmenu="handleContextMenu"
    @pointerdown="startMove"
  >
    <div v-if="image && imageRef" class="pin-surface" :style="imageStyle">
      <img :src="image" alt="置顶截图" draggable="false" />
      <PinTextLayer
        v-if="textSelectable && textDocument?.words.length"
        :width="imageRef.widthPx"
        :height="imageRef.heightPx"
        :document="textDocument"
        :selection="textSelection"
        :copying="textCopying || outputPending"
        @select="textSelection = $event"
        @copy="requestTextCopy('selection')"
      />
    </div>
    <p v-if="error" class="pin-message" role="alert">{{ error }}</p>
    <p v-else-if="!image" class="pin-message" role="status">正在打开贴图…</p>
    <p v-else-if="notice" class="pin-message" role="status">{{ notice }}</p>
    <p v-else-if="textProgress" class="pin-message" role="status">{{ textProgress }}</p>
    <p v-else-if="textSelectable && textUnavailable" class="pin-message" role="status">
      {{ textUnavailable }}
    </p>
    <div v-else-if="textSelectable && textFailure" class="pin-message" role="status">
      <span>{{ textFailure }}</span>
      <button class="pin-retry" type="button" @click="retryText">重试识别</button>
    </div>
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

.pin-movable {
  cursor: grab;
}

.pin-surface {
  position: relative;
  max-width: 100%;
  max-height: 100%;
}

.pin-surface img {
  display: block;
  width: 100%;
  height: 100%;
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

.pin-retry {
  margin-inline-start: 4px;
  padding: 2px 6px;
  border: 1px solid var(--paper-edge);
  border-radius: 4px;
  background: var(--paper);
  color: var(--primary-ink);
  font: inherit;
  cursor: pointer;
  pointer-events: auto;
}
</style>
