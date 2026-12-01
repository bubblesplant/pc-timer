<script setup vapor lang="ts">
import type {
  Annotation,
  EditChange,
  ImageRef,
  JobSnapshot,
  OcrResult,
  OcrWord,
  Point,
  Rect,
} from '../toolbox/toolboxApi'
import {
  computed,
  nextTick,
  onMounted,
  onUnmounted,
  ref,
  shallowRef,
  useTemplateRef,
  watch,
} from 'vue'
import { readImageUrl, sameImage, toolboxError, toolboxRequest } from '../toolbox/toolboxApi'
import ToolboxIcon from '../toolbox/ToolboxIcon.vue'
import { clientToImage, positionToolbar, rectBetween } from './geometry'
import OcrPanel from './OcrPanel.vue'
import { useImageJob } from './useImageJob'
import { usePngPreview } from './usePngPreview'

type Tool = Annotation['kind']
type OutputAction = 'copyImage' | 'saveImage'

interface Gesture {
  pointerId: number
  tool: Tool
  start: Point
  end: Point
  points: Point[]
}

const props = withDefaults(
  defineProps<{
    image: ImageRef
    anchor?: Rect
    workArea?: Rect
    languages?: string[]
    ocrUnavailable?: string
    pngSupported?: boolean
    finishing?: boolean
  }>(),
  { languages: () => [], pngSupported: true },
)

const emit = defineEmits<{
  edit: [image: ImageRef]
  finish: [image: ImageRef]
  close: []
}>()

const tools = [
  { id: 'rectangle', label: '矩形' },
  { id: 'arrow', label: '箭头' },
  { id: 'pen', label: '画笔' },
  { id: 'text', label: '文字' },
  { id: 'mosaic', label: '马赛克' },
] as const

const activeTool = ref<Tool | null>(null)
const color = ref('#7746c6')
const { url: imageUrl, replace: replaceImageUrl } = usePngPreview()
const loading = ref(false)
const editing = ref(false)
const operation = ref<'ocr' | 'copyImage' | 'saveImage' | 'pin' | 'text' | null>(null)
const error = ref('')
const notice = ref('')
const gesture = shallowRef<Gesture | null>(null)
const textPoint = shallowRef<Point | null>(null)
const textValue = ref('')
const textInput = useTemplateRef<HTMLInputElement>('text-input')
const toolbar = useTemplateRef<HTMLElement>('toolbar')
const toolbarSize = ref({ width: 0, height: 0 })
const ocrOpen = ref(false)
const ocrResult = shallowRef<OcrResult | null>(null)
const ocrError = ref('')
const highlights = shallowRef<OcrWord[]>([])
const job = useImageJob()
const jobPending = job.pending
const cancelling = job.cancelling
const cancelError = job.cancelError
const busy = computed(
  () => loading.value || editing.value || operation.value !== null || Boolean(props.finishing),
)
const stroke = computed(() => ({ color: `${color.value}FF`, widthPx: 4 }))
const dimensions = computed(() => `${props.image.widthPx} × ${props.image.heightPx}`)
const fontSize = computed(() => Math.max(18, Math.round(props.image.heightPx * 0.042)))
const viewBox = computed(() => `0 0 ${props.image.widthPx} ${props.image.heightPx}`)
const draftRect = computed(() =>
  gesture.value ? rectBetween(gesture.value.start, gesture.value.end) : null,
)
const surfaceStyle = computed(() => {
  const anchor = props.anchor
  if (anchor)
    return {
      left: `${anchor.x}px`,
      top: `${anchor.y}px`,
      width: `${anchor.width}px`,
      height: `${anchor.height}px`,
    }
  const { widthPx, heightPx } = props.image
  return {
    aspectRatio: `${widthPx} / ${heightPx}`,
    width: `min(100%, ${Math.max(widthPx, 200)}px, ${(38 * widthPx) / heightPx}vh)`,
  }
})

const toolbarStyle = computed(() => {
  if (!props.anchor || !props.workArea) return undefined
  const { x, y } = positionToolbar(props.anchor, props.workArea, toolbarSize.value)
  return { left: `${x}px`, top: `${y}px`, maxWidth: `${Math.max(1, props.workArea.width - 16)}px` }
})

const activity = computed(() => {
  if (props.finishing) return '正在结束截图…'
  if (loading.value) return '正在加载成图…'
  if (editing.value) return '正在更新标注…'
  if (operation.value === 'ocr') return '正在本地识字…'
  if (operation.value === 'copyImage') return '正在复制图片…'
  if (operation.value === 'saveImage') return '正在保存图片…'
  if (operation.value === 'pin') return '正在贴到桌面…'
  if (operation.value === 'text') return '正在复制文字…'
  return ''
})

let mounted = false

function isCurrent(image: ImageRef) {
  return mounted && sameImage(image, props.image)
}

watch(
  [() => props.image.assetId, () => props.image.revision],
  async (_identity, _previous, cleanup) => {
    const image = props.image
    let outdated = false
    cleanup(() => {
      outdated = true
    })
    loading.value = true
    replaceImageUrl()
    gesture.value = null
    textPoint.value = null
    ocrResult.value = null
    ocrError.value = ''
    error.value = ''
    notice.value = ''
    highlights.value = []
    try {
      const url = await readImageUrl(image, 'preview', 1920)
      replaceImageUrl(url, !outdated)
    } catch (failure) {
      if (!outdated) error.value = toolboxError(failure, '无法打开这一版成图。请重新截图。')
    } finally {
      if (!outdated) loading.value = false
    }
  },
  { immediate: true },
)

watch(
  toolbar,
  (element, _old, cleanup) => {
    if (!element) return
    const measure = () => {
      toolbarSize.value = { width: element.offsetWidth, height: element.offsetHeight }
    }
    measure()
    const observer = new ResizeObserver(measure)
    observer.observe(element)
    cleanup(() => observer.disconnect())
  },
  { flush: 'post' },
)

function chooseTool(tool: Tool) {
  activeTool.value = activeTool.value === tool ? null : tool
  textPoint.value = null
  notice.value = activeTool.value === 'text' ? '在成图上点击文字的位置。' : ''
  if (activeTool.value) ocrOpen.value = false
}

function chooseMore(tool: Tool, event: MouseEvent) {
  chooseTool(tool)
  const button = event.currentTarget as HTMLElement
  button.closest('details')?.removeAttribute('open')
}

function pointerPoint(event: PointerEvent) {
  const bounds = (event.currentTarget as SVGElement).getBoundingClientRect()
  return clientToImage({ x: event.clientX, y: event.clientY }, bounds, {
    width: props.image.widthPx,
    height: props.image.heightPx,
  })
}

function beginDrag(event: PointerEvent) {
  const tool = activeTool.value
  if (!tool || busy.value || !imageUrl.value || event.button !== 0 || gesture.value) return
  const point = pointerPoint(event)
  gesture.value = { pointerId: event.pointerId, tool, start: point, end: point, points: [point] }
  ;(event.currentTarget as SVGElement).setPointerCapture(event.pointerId)
  event.preventDefault()
}

function moveDrag(event: PointerEvent) {
  const current = gesture.value
  if (!current || event.pointerId !== current.pointerId) return
  const end = pointerPoint(event)
  if (end.x === current.end.x && end.y === current.end.y) return
  const points =
    current.tool === 'pen' && current.points.length < 2047
      ? [...current.points, end]
      : current.points
  gesture.value = { ...current, end, points }
}

function completeDrag(event: PointerEvent) {
  const current = gesture.value
  if (!current || event.pointerId !== current.pointerId) return
  gesture.value = null
  const end = pointerPoint(event)
  const bounds = rectBetween(current.start, end)
  if (current.tool === 'text') {
    textValue.value = ''
    textPoint.value = {
      x: Math.min(end.x, props.image.widthPx - 1),
      y: Math.min(end.y, props.image.heightPx - 1),
    }
    void nextTick(() => textInput.value?.focus())
  } else if (current.tool === 'arrow' && (bounds.width || bounds.height)) {
    void apply({
      kind: 'apply',
      operation: { kind: 'arrow', start: current.start, end, stroke: stroke.value },
    })
  } else if (
    current.tool === 'pen' &&
    (current.points.length > 1 || bounds.width || bounds.height)
  ) {
    void apply({
      kind: 'apply',
      operation: { kind: 'pen', points: [...current.points, end], stroke: stroke.value },
    })
  } else if (current.tool === 'rectangle' && bounds.width && bounds.height) {
    void apply({ kind: 'apply', operation: { kind: 'rectangle', bounds, stroke: stroke.value } })
  } else if (current.tool === 'mosaic' && bounds.width && bounds.height) {
    void apply({ kind: 'apply', operation: { kind: 'mosaic', bounds, blockSizePx: 13 } })
  }
}

function placeText() {
  const position = textPoint.value
  if (!position || !textValue.value.trim()) return
  void apply({
    kind: 'apply',
    operation: {
      kind: 'text',
      position,
      text: textValue.value,
      color: stroke.value.color,
      fontSizePx: fontSize.value,
    },
  })
}

async function apply(change: EditChange) {
  if (busy.value || !imageUrl.value) return
  const image = props.image
  error.value = ''
  notice.value = ''
  editing.value = true
  try {
    const updated = await toolboxRequest<ImageRef>('image_edit', { image, change })
    if (isCurrent(image)) {
      textPoint.value = null
      emit('edit', updated)
    }
  } catch (failure) {
    if (isCurrent(image)) error.value = toolboxError(failure, '无法应用标注，请重试。')
  } finally {
    if (mounted) editing.value = false
  }
}

async function output(action: OutputAction) {
  if (busy.value || !imageUrl.value || !props.pngSupported) return
  const image = props.image
  error.value = ''
  notice.value = ''
  operation.value = action
  try {
    const result = await job.run(() =>
      toolboxRequest<JobSnapshot<{ action: OutputAction; format: string }>>('image_output', {
        image,
        action,
        options: { format: 'png' },
      }),
    )
    if (!isCurrent(image) || !result) return
    if (result.state === 'failed') throw result.error
    if (result.state === 'cancelled') {
      notice.value = action === 'saveImage' ? '已取消保存，标注仍然保留。' : '已取消复制。'
      return
    }
    if (result.state === 'succeeded') {
      notice.value = action === 'copyImage' ? '已复制图片。' : '已保存 PNG。'
      if (props.anchor) emit('finish', image)
    }
  } catch (failure) {
    if (isCurrent(image)) error.value = toolboxError(failure, '无法输出图片，标注仍然保留。')
  } finally {
    if (mounted) operation.value = null
  }
}

async function createPin() {
  if (busy.value || !imageUrl.value) return
  const image = props.image
  error.value = ''
  notice.value = ''
  operation.value = 'pin'
  try {
    await toolboxRequest<{ pinId: string; revision: number }>('pin_create', {
      source: { kind: 'image', image },
    })
    if (isCurrent(image)) {
      notice.value = '图片已贴到桌面。'
      if (props.anchor) emit('finish', image)
    }
  } catch (failure) {
    if (isCurrent(image)) error.value = toolboxError(failure, '无法创建桌面贴图。')
  } finally {
    if (mounted) operation.value = null
  }
}

function openOcr() {
  if (busy.value || !imageUrl.value) return
  activeTool.value = null
  textPoint.value = null
  ocrOpen.value = true
  if (!ocrResult.value && props.languages.length) {
    void scan(
      props.languages.find((value) => value === 'eng+chi_sim' || value === 'chi_sim') ??
        props.languages[0]!,
    )
  }
}

async function scan(language: string) {
  if (busy.value || !props.languages.includes(language)) return
  const image = props.image
  operation.value = 'ocr'
  ocrError.value = ''
  notice.value = ''
  try {
    const result = await job.run(() =>
      toolboxRequest<JobSnapshot<OcrResult>>('ocr_start', { image, language }),
    )
    if (!isCurrent(image) || !result) return
    if (result.state === 'failed') throw result.error
    if (result.state === 'succeeded') ocrResult.value = result.result
    if (result.state === 'cancelled') notice.value = '已取消识字。'
  } catch (failure) {
    if (isCurrent(image)) ocrError.value = toolboxError(failure, '识字未完成，请重试。')
  } finally {
    if (mounted) operation.value = null
  }
}

function closeOcr() {
  ocrOpen.value = false
  highlights.value = []
  if (operation.value === 'ocr') void job.cancel()
}

async function copyText(text: string) {
  if (busy.value || !text) return
  operation.value = 'text'
  notice.value = ''
  ocrError.value = ''
  try {
    await toolboxRequest<{ status: 'copied' }>('text_copy', { text })
    if (mounted) notice.value = '已复制文字。'
  } catch (failure) {
    if (mounted) ocrError.value = toolboxError(failure, '无法复制文字。')
  } finally {
    if (mounted) operation.value = null
  }
}

function handleKey(event: KeyboardEvent) {
  if (event.key === 'Escape') {
    if (textPoint.value) textPoint.value = null
    else if (ocrOpen.value) closeOcr()
    else if (jobPending.value) void job.cancel()
    else if (!busy.value) emit('close')
    event.preventDefault()
    return
  }
  if (
    event.target instanceof HTMLElement &&
    event.target.matches('input, textarea, select, [contenteditable]')
  )
    return
  if (event.ctrlKey && event.key.toLowerCase() === 'z') {
    event.preventDefault()
    void apply({ kind: event.shiftKey ? 'redo' : 'undo' })
  }
}

onMounted(() => {
  mounted = true
  window.addEventListener('keydown', handleKey)
})

onUnmounted(() => {
  mounted = false
  window.removeEventListener('keydown', handleKey)
})
</script>

<template>
  <section class="toolbox-editor" :class="{ 'is-overlay-editor': anchor }" aria-label="截图标注">
    <div class="editor-stage" :aria-busy="loading">
      <div class="editor-surface" :style="surfaceStyle">
        <img v-if="imageUrl" :src="imageUrl" alt="当前成图" draggable="false" />
        <svg
          v-if="imageUrl"
          class="editor-markup"
          :class="{ 'is-drawing': activeTool }"
          :viewBox="viewBox"
          preserveAspectRatio="none"
          aria-hidden="true"
          @pointerdown="beginDrag"
          @pointermove="moveDrag"
          @pointerup="completeDrag"
          @pointercancel="gesture = null"
          @lostpointercapture="gesture = null"
        >
          <rect
            v-for="word in highlights"
            :key="word.id"
            :x="word.rect.x"
            :y="word.rect.y"
            :width="word.rect.width"
            :height="word.rect.height"
            class="ocr-word"
          />
          <rect
            v-if="draftRect && (gesture?.tool === 'rectangle' || gesture?.tool === 'mosaic')"
            :x="draftRect.x"
            :y="draftRect.y"
            :width="draftRect.width"
            :height="draftRect.height"
            :fill="gesture.tool === 'mosaic' ? '#16172588' : 'none'"
            :stroke="color"
            :stroke-width="stroke.widthPx"
          />
          <line
            v-if="gesture?.tool === 'arrow'"
            :x1="gesture.start.x"
            :y1="gesture.start.y"
            :x2="gesture.end.x"
            :y2="gesture.end.y"
            :stroke="color"
            :stroke-width="stroke.widthPx"
          />
          <polyline
            v-if="gesture?.tool === 'pen'"
            :points="gesture.points.map(({ x, y }) => `${x},${y}`).join(' ')"
            :stroke="color"
            :stroke-width="stroke.widthPx"
            fill="none"
          />
        </svg>
        <span class="editor-dimensions">{{ dimensions }}</span>
      </div>
    </div>

    <div ref="toolbar" class="editor-toolbar" :style="toolbarStyle" aria-label="截图工具条">
      <div class="editor-tools" aria-label="标注工具">
        <button
          v-for="tool in tools"
          :key="tool.id"
          type="button"
          class="toolbox-button is-icon"
          :class="{ 'optional-tool': tool.id === 'text' || tool.id === 'mosaic' }"
          :aria-label="tool.label"
          :title="tool.label"
          :aria-pressed="activeTool === tool.id"
          :disabled="busy || !imageUrl"
          @click="chooseTool(tool.id)"
        >
          <ToolboxIcon :name="tool.id" />
        </button>
        <details class="editor-more">
          <summary class="toolbox-button is-icon" aria-label="更多标注" title="更多标注">
            <ToolboxIcon name="more" />
          </summary>
          <div class="editor-more-list">
            <button
              v-for="tool in tools.slice(3)"
              :key="tool.id"
              type="button"
              class="toolbox-button"
              :disabled="busy || !imageUrl"
              @click="chooseMore(tool.id, $event)"
            >
              {{ tool.label }}
            </button>
          </div>
        </details>
        <input
          v-if="activeTool && activeTool !== 'mosaic'"
          v-model="color"
          type="color"
          aria-label="标注颜色"
          title="标注颜色"
          :disabled="busy"
        />
        <button
          type="button"
          class="toolbox-button is-icon"
          aria-label="撤销"
          title="撤销"
          :disabled="busy || !imageUrl"
          @click="apply({ kind: 'undo' })"
        >
          <ToolboxIcon name="undo" />
        </button>
        <button
          type="button"
          class="toolbox-button is-icon"
          aria-label="重做"
          title="重做"
          :disabled="busy || !imageUrl"
          @click="apply({ kind: 'redo' })"
        >
          <ToolboxIcon name="redo" />
        </button>
      </div>
      <div class="editor-actions" aria-label="成图操作">
        <button type="button" class="toolbox-button" :disabled="busy || !imageUrl" @click="openOcr">
          识字
        </button>
        <button
          type="button"
          class="toolbox-button"
          :disabled="busy || !imageUrl"
          @click="createPin"
        >
          贴到桌面
        </button>
        <button
          type="button"
          class="toolbox-button"
          :disabled="busy || !imageUrl || !pngSupported"
          @click="output('saveImage')"
        >
          保存
        </button>
        <button
          type="button"
          class="toolbox-button is-primary"
          :disabled="busy || !imageUrl || !pngSupported"
          @click="output('copyImage')"
        >
          复制图片
        </button>
        <button
          v-if="anchor"
          type="button"
          class="toolbox-button is-icon"
          title="完成截图"
          aria-label="完成截图"
          :disabled="busy || !imageUrl"
          @click="emit('finish', image)"
        >
          <ToolboxIcon name="check" />
        </button>
        <button
          type="button"
          class="toolbox-button is-icon"
          title="取消截图"
          aria-label="取消截图"
          :disabled="editing || operation !== null || finishing"
          @click="emit('close')"
        >
          <ToolboxIcon name="close" />
        </button>
      </div>
      <form v-if="textPoint" class="editor-text-form" @submit.prevent="placeText">
        <input
          ref="text-input"
          v-model="textValue"
          :disabled="busy"
          maxlength="120"
          aria-label="标注文字"
          placeholder="输入标注文字"
        />
        <button
          type="submit"
          class="toolbox-button is-primary"
          :disabled="busy || !textValue.trim()"
        >
          添加
        </button>
        <button type="button" class="toolbox-button" :disabled="busy" @click="textPoint = null">
          取消
        </button>
      </form>
      <div v-if="activity || notice || error || cancelError" class="editor-status">
        <p v-if="error || cancelError" class="toolbox-warning" role="alert">
          {{ error || cancelError }}
        </p>
        <p v-else class="toolbox-muted" role="status">{{ activity || notice }}</p>
        <button
          v-if="jobPending"
          type="button"
          class="toolbox-button"
          :disabled="cancelling"
          @click="job.cancel"
        >
          {{ cancelling ? '取消中…' : '取消处理' }}
        </button>
      </div>
    </div>

    <OcrPanel
      v-if="ocrOpen"
      class="editor-ocr"
      :result="ocrResult"
      :languages="languages"
      :busy="busy"
      :error="
        ocrError || (!languages.length ? ocrUnavailable || '本机没有可用的离线识字语言资源。' : '')
      "
      @scan="scan"
      @highlight="highlights = $event"
      @copy="copyText"
      @close="closeOcr"
    />
  </section>
</template>

<style scoped>
.toolbox-editor {
  display: grid;
  min-width: 0;
  gap: 9px;
  container-type: inline-size;
}

.editor-stage {
  display: grid;
  min-height: clamp(156px, 38vh, 470px);
  min-width: 0;
  place-items: center;
  padding: 12px;
  overflow: hidden;
  border-radius: 9px;
  background: radial-gradient(ellipse at 48% 25%, #f1ebfc, #e2daee);
}

.editor-surface {
  position: relative;
  box-shadow:
    0 0 0 1px var(--selection),
    0 4px 16px #45364c30;
}

.editor-surface img,
.editor-markup {
  position: absolute;
  inset: 0;
  display: block;
  width: 100%;
  height: 100%;
}

.editor-surface img {
  pointer-events: none;
  user-select: none;
  object-fit: fill;
}

.editor-markup {
  stroke: none;
  touch-action: none;
}

.editor-markup.is-drawing {
  cursor: crosshair;
}

.ocr-word {
  fill: #fadf5070;
  stroke: #f1bd36;
  stroke-width: 2;
}

.editor-dimensions {
  position: absolute;
  top: 5px;
  left: 5px;
  padding: 2px 7px;
  border-radius: 6px;
  background: #2d213cda;
  color: white;
  font: 500 12px var(--numbers);
  pointer-events: none;
  white-space: nowrap;
}

.editor-toolbar {
  display: flex;
  width: max-content;
  max-width: 100%;
  flex-wrap: wrap;
  gap: 4px 8px;
  align-items: center;
  justify-content: center;
  justify-self: center;
  padding: 5px;
  border: 1px solid var(--paper-edge);
  border-radius: 11px;
  background: var(--paper-bright);
  box-shadow: 0 3px 12px #3d26382b;
}

.editor-tools,
.editor-actions,
.editor-status,
.editor-text-form {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  align-items: center;
  justify-content: center;
}

.editor-tools input[type='color'] {
  width: 28px;
  height: 28px;
  padding: 2px;
  border: 1px solid var(--paper-edge);
  border-radius: 5px;
  background: var(--paper-bright);
}

.editor-toolbar .toolbox-button {
  min-height: 31px;
  padding-inline: 7px;
  font-size: 12px;
}

.editor-toolbar .is-icon {
  min-width: 31px;
  padding-inline: 4px;
}

.editor-status,
.editor-text-form {
  width: 100%;
}

.editor-text-form input {
  width: min(240px, 55%);
  min-width: 80px;
  padding: 4px 7px;
  border: 1px solid var(--paper-edge);
  border-radius: 6px;
  color: var(--ink);
  font-size: 13px;
}

.editor-more {
  position: relative;
  display: none;
}

.editor-more summary {
  cursor: pointer;
  list-style: none;
}

.editor-more-list {
  position: absolute;
  z-index: 2;
  top: 100%;
  left: 0;
  display: grid;
  min-width: 88px;
  gap: 4px;
  padding: 4px;
  border: 1px solid var(--paper-edge);
  border-radius: 7px;
  background: var(--paper-bright);
  box-shadow: 0 3px 9px #3d26382b;
}

.is-overlay-editor {
  position: fixed;
  z-index: 2;
  inset: 0;
  pointer-events: none;
}

.is-overlay-editor .editor-stage {
  display: block;
  padding: 0;
  border-radius: 0;
  background: transparent;
}

.is-overlay-editor .editor-surface {
  position: absolute;
  border: none;
  box-shadow:
    0 0 0 2px var(--selection),
    0 0 0 200vmax #19142d8a;
  pointer-events: auto;
}

.is-overlay-editor .editor-toolbar {
  position: absolute;
  z-index: 3;
  pointer-events: auto;
}

.is-overlay-editor .editor-ocr {
  position: absolute;
  z-index: 4;
  top: 12px;
  right: 12px;
  width: min(360px, calc(100% - 24px));
  max-height: calc(100% - 24px);
  overflow: auto;
  pointer-events: auto;
}

@container (max-width: 620px) {
  .editor-more {
    display: block;
  }

  .editor-tools .optional-tool {
    display: none;
  }
}
</style>
