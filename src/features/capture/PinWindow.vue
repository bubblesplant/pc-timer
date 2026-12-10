<script setup vapor lang="ts">
import type { PinSnapshot, PinUpdateAction } from '../pin/pinApi'
import type { JobSnapshot } from '../toolbox/toolboxApi'
import type { PinTextSource } from './usePinText'
import { computed, onMounted, onUnmounted, ref, shallowRef } from 'vue'
import { pinChanged } from '../pin/pinApi'
import { readImageUrl, toolboxError, toolboxListen, toolboxRequest } from '../toolbox/toolboxApi'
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
  | 'addToCollage'
  | 'close'

const props = defineProps<{ pinId: string; controls?: boolean }>()
const pinDetails = shallowRef<(PinSnapshot & PinTextSource) | null>(null)
const pinState = shallowRef<PinSnapshot | null>(null)
const imageRef = computed(() => pinDetails.value?.image)
const pixelRatio = ref(window.devicePixelRatio)
const imageStyle = computed(() => {
  const current = imageRef.value
  const appearance = pinState.value
  if (!current || !appearance) return
  const scale = appearance.originalSize ? 1 : appearance.scale
  const opacity = appearance.originalSize ? 100 : appearance.opacity
  return {
    width: `${Math.max(1, Math.round(current.widthPx * scale)) / pixelRatio.value}px`,
    height: `${Math.max(1, Math.round(current.heightPx * scale)) / pixelRatio.value}px`,
    opacity: (appearance.clickThrough ? Math.min(opacity, 50) : opacity) / 100,
  }
})
const { url: image, replace: replaceImage } = usePngPreview()
const job = useImageJob()
const { pending: outputPending } = job
const error = ref('')
const imageError = ref('')
const notice = ref('')
const closing = ref(false)
const menuOpen = ref(false)
const togglingControls = ref(false)
const openingCollage = ref(false)
let mounted = false
let noticeTimer: number | undefined
let stopListening: (() => void) | undefined
let wheelFrame = 0
let wheelInFlight = false
let wheelFactor = 1
let wheelOpacity = 0
let loadingImage = false
let dragging = false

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

function acceptPinState(state: PinSnapshot) {
  if (!pinState.value || state.revision > pinState.value.revision) {
    if (state.clickThrough && !pinState.value?.clickThrough) textSelection.value = null
    pinState.value = state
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
    const unlisten = await toolboxListen<PinSnapshot>(pinChanged, acceptPinState)
    if (!mounted) {
      unlisten()
      return
    }
    stopListening = unlisten
    const pin = await toolboxRequest<PinSnapshot & PinTextSource>('pin_get', {
      pinId: props.pinId,
    })
    if (!mounted) return
    acceptPinState(pin)
    pinDetails.value = pin
    await loadImage()
  } catch (failure) {
    if (mounted) error.value = toolboxError(failure, '这张贴图已不可用。')
  }
}

async function loadImage() {
  const source = imageRef.value
  if (!source || loadingImage) return
  loadingImage = true
  imageError.value = ''
  try {
    // A batch can open several windows together. Wait briefly for an image-rendering slot.
    const waits = [0, 100, 220, 450, 900]
    for (const wait of waits) {
      if (wait) await new Promise<void>((resolve) => window.setTimeout(resolve, wait))
      if (!mounted) return
      try {
        const url = await readImageUrl(source, 'full')
        replaceImage(url, mounted)
        if (mounted) prepareText()
        return
      } catch (failure) {
        const busy =
          typeof failure === 'object' && failure && 'code' in failure && failure.code === 'BUSY'
        if (!busy || wait === waits.at(-1)) throw failure
      }
    }
  } catch (failure) {
    if (mounted) imageError.value = toolboxError(failure, '无法读取贴图像素。')
  } finally {
    loadingImage = false
  }
}

async function updatePin(action: PinUpdateAction, fallback: string) {
  try {
    const next = await toolboxRequest<PinSnapshot>('pin_update', { pinId: props.pinId, action })
    if (mounted) acceptPinState(next)
  } catch (failure) {
    if (mounted) error.value = toolboxError(failure, fallback)
  }
}

async function restorePointer() {
  if (togglingControls.value) return
  clearMessages()
  togglingControls.value = true
  await updatePin({ kind: 'setClickThrough', value: false }, '无法退出鼠标穿透。')
  if (mounted) togglingControls.value = false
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

async function addToCollage() {
  const current = imageRef.value
  if (!current || openingCollage.value || closing.value) return
  clearMessages()
  openingCollage.value = true
  try {
    await toolboxRequest('collage_add_image', { image: current })
  } catch (failure) {
    if (mounted) error.value = toolboxError(failure, '无法把贴图加入拼图。')
  } finally {
    if (mounted) openingCollage.value = false
  }
}

async function openMenu(nearCursor: boolean) {
  if (closing.value || menuOpen.value || outputPending.value) return
  menuOpen.value = true
  try {
    const result = await toolboxRequest<PinSnapshot & { action: PinMenuAction | null }>(
      'pin_menu',
      {
        nearCursor,
        textSelectable: textSelectable.value,
        hasTextSelection: Boolean(selectedText.value),
      },
    )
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
    else if (action === 'addToCollage') void addToCollage()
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

async function dragWindow(native: boolean) {
  if (dragging) return
  dragging = !native
  try {
    await toolboxRequest('pin_drag', native ? { kind: 'native' } : undefined)
  } catch (failure) {
    if (mounted) error.value = toolboxError(failure, '无法移动贴图窗口。')
  } finally {
    dragging = false
  }
}

function startMove(event: PointerEvent) {
  if (event.defaultPrevented || !event.isPrimary || closing.value) return
  if (event.button === 1) {
    event.preventDefault()
    if (pinState.value?.locked === false) {
      void updatePin({ kind: 'toggleOriginal' }, '无法切换原尺寸。')
    }
    return
  }
  if (event.button !== 0) return
  const target = event.target instanceof Element ? event.target : null
  if (target?.closest('.pin-retry')) return
  if (!event.altKey) {
    textSelection.value = null
    if (textSelectable.value && textRecognizing.value && target?.closest('.pin-surface')) return
  }
  if (pinState.value?.locked !== false) return
  event.preventDefault()
  void dragWindow(event.pointerType !== 'mouse')
}

function dragControls(event: PointerEvent) {
  if (event.button !== 0 || !event.isPrimary) return
  event.preventDefault()
  void dragWindow(true)
}

function queueWheelUpdate() {
  if (!wheelFrame && !wheelInFlight && (wheelFactor !== 1 || wheelOpacity !== 0)) {
    wheelFrame = window.requestAnimationFrame(() => void applyWheelUpdate())
  }
}

async function applyWheelUpdate() {
  wheelFrame = 0
  wheelInFlight = true
  const scale = wheelFactor
  const opacity = wheelOpacity
  wheelFactor = 1
  wheelOpacity = 0
  if (scale !== 1 && !pinState.value?.locked) {
    await updatePin({ kind: 'scaleBy', factor: scale }, '无法调整贴图大小。')
  }
  if (opacity !== 0 && mounted) {
    await updatePin({ kind: 'changeOpacity', amount: opacity }, '无法调整贴图不透明度。')
  }
  wheelInFlight = false
  if (mounted) queueWheelUpdate()
}

function handleWheel(event: WheelEvent) {
  if (!pinState.value || closing.value || menuOpen.value || event.deltaY === 0) return
  event.preventDefault()
  const direction = event.deltaY < 0 ? 1 : -1
  if (event.ctrlKey) wheelOpacity += direction * 5
  else if (!pinState.value.locked) wheelFactor *= (event.altKey ? 1.025 : 1.12) ** direction
  queueWheelUpdate()
}

function handleKey(event: KeyboardEvent) {
  if (event.defaultPrevented || event.isComposing) return
  if (props.controls) {
    if (event.key === 'Escape') {
      event.preventDefault()
      if (!event.repeat) void restorePointer()
    }
    return
  }
  if (menuOpen.value || closing.value) return
  if (event.key === 'Escape') {
    event.preventDefault()
    if (event.repeat) return
    if (dragging) {
      void toolboxRequest('pin_drag', { kind: 'cancel' }).catch((failure: unknown) => {
        if (mounted) error.value = toolboxError(failure, '无法取消贴图拖动。')
      })
    } else if (textCopying.value && textRecognizing.value) cancelTextCopy()
    else if (textSelection.value) textSelection.value = null
    else if (pinState.value?.locked === false) void closePin()
  } else if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) {
    event.preventDefault()
    if (!event.repeat) void openMenu(false)
  } else if (event.altKey && !event.ctrlKey && !event.shiftKey && !event.metaKey) {
    if (event.key.toLowerCase() === 'd') {
      event.preventDefault()
      if (!event.repeat) void addToCollage()
    }
  } else if (!event.altKey && !event.metaKey) {
    const key = event.key.toLowerCase()
    if (key === 'c' && event.shiftKey && !event.ctrlKey) {
      event.preventDefault()
      if (!event.repeat) requestTextCopy('all')
    } else if (key === 'c' && event.ctrlKey && !event.shiftKey) {
      event.preventDefault()
      if (!event.repeat) {
        if (selectedText.value) requestTextCopy('selection')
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
  if (!props.controls) {
    window.addEventListener('resize', syncPixelRatio)
    window.addEventListener('wheel', handleWheel, { passive: false })
    void openPin()
  }
})

onUnmounted(() => {
  mounted = false
  stopListening?.()
  window.cancelAnimationFrame(wheelFrame)
  window.clearTimeout(noticeTimer)
  window.removeEventListener('keydown', handleKey)
  window.removeEventListener('resize', syncPixelRatio)
  window.removeEventListener('wheel', handleWheel)
})
</script>

<template>
  <main v-if="controls" class="pin-controls" aria-label="贴图鼠标穿透控制条" @contextmenu.prevent>
    <span
      class="pin-grip"
      title="拖动穿透控制条"
      aria-hidden="true"
      @pointerdown="dragControls"
    ></span>
    <button
      class="pin-control-button"
      type="button"
      :disabled="togglingControls"
      :title="error || '恢复贴图操作（Esc）'"
      @click="restorePointer"
    >
      {{ error ? '重试退出穿透' : '退出鼠标穿透' }}
    </button>
  </main>
  <main
    v-else
    class="pin-window"
    aria-label="桌面贴图"
    :class="{ 'pin-movable': pinState?.locked === false }"
    @contextmenu="handleContextMenu"
    @pointerdown="startMove"
  >
    <div v-if="image && imageRef" class="pin-surface" :style="imageStyle">
      <img :src="image" :alt="pinState?.name || '桌面贴图'" draggable="false" />
      <PinTextLayer
        v-if="textSelectable && textDocument?.words.length && !pinState?.clickThrough"
        :width="imageRef.widthPx"
        :height="imageRef.heightPx"
        :document="textDocument"
        :selection="textSelection"
        :copying="textCopying || outputPending"
        @select="textSelection = $event"
        @copy="requestTextCopy('selection')"
      />
    </div>
    <template v-if="!pinState?.clickThrough">
      <p v-if="error" class="pin-message" role="alert">{{ error }}</p>
      <div v-else-if="imageError" class="pin-message" role="status">
        <span>{{ imageError }}</span>
        <button class="pin-retry" type="button" @click="loadImage">重试打开</button>
      </div>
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
    </template>
  </main>
</template>

<style scoped>
.pin-controls {
  position: fixed;
  inset: 1px;
  display: grid;
  grid-template-columns: 32px 1fr;
  align-items: center;
  border: 1px solid var(--paper-edge);
  border-radius: 8px;
  background: var(--paper-bright);
  color: var(--ink);
  user-select: none;
}

.pin-grip {
  display: grid;
  height: 100%;
  place-items: center;
  cursor: grab;
  touch-action: none;
}

.pin-grip::before {
  width: 3px;
  height: 3px;
  border-radius: 50%;
  background: var(--muted-ink);
  box-shadow:
    0 -5px var(--muted-ink),
    0 5px var(--muted-ink);
  content: '';
}

.pin-control-button {
  justify-self: stretch;
  min-height: 28px;
  margin-right: 3px;
  padding: 2px 5px;
  border: 0;
  border-radius: 5px;
  background: transparent;
  color: var(--primary-ink);
  font:
    650 13px/1.1 system-ui,
    sans-serif;
  cursor: pointer;
}

.pin-control-button:hover {
  background: var(--bookmark);
}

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
