<script setup vapor lang="ts">
import type { JobSnapshot } from '../toolbox/toolboxApi'
import type {
  PinImportResult,
  PinImportSource,
  PinManageAction,
  PinSnapshot,
  PinUpdateAction,
} from './pinApi'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { onMounted, onUnmounted, ref, shallowRef } from 'vue'
import { useImageJob } from '../capture/useImageJob'
import { toolboxError, toolboxListen, toolboxRequest } from '../toolbox/toolboxApi'
import { pinsChanged } from './pinApi'

const props = defineProps<{ desktop: boolean }>()
const pins = shallowRef<PinSnapshot[]>([])
const loading = ref(true)
const busy = ref(false)
const dragging = ref(false)
const listingError = ref('')
const dropError = ref('')
const failureMessage = ref('')
const notice = ref('')
const failedFiles = shallowRef<PinImportResult['failed']>([])
const output = useImageJob()
const scaleOptions = [0.25, 0.5, 0.75, 1, 1.5, 2]
let mounted = false
let refreshSequence = 0
let detachPins: (() => void) | undefined
let detachDrag: (() => void | Promise<void>) | undefined

async function refresh() {
  const sequence = ++refreshSequence
  try {
    const next = await toolboxRequest<PinSnapshot[]>('pin_list')
    if (mounted && sequence === refreshSequence) {
      pins.value = next
      listingError.value = ''
    }
  } catch (failure) {
    if (mounted && sequence === refreshSequence) {
      listingError.value = toolboxError(failure, '无法读取当前贴图。')
    }
  } finally {
    if (mounted && sequence === refreshSequence) loading.value = false
  }
}

async function connectList() {
  try {
    const remove = await toolboxListen(pinsChanged, () => void refresh())
    if (!mounted) {
      remove()
      return
    }
    detachPins = remove
    await refresh()
  } catch (failure) {
    if (mounted) {
      loading.value = false
      listingError.value = toolboxError(failure, '无法订阅贴图列表。')
    }
  }
}

async function connectDrag() {
  try {
    const remove = await getCurrentWebview().onDragDropEvent(({ payload }) => {
      if (!mounted) return
      dragging.value = !busy.value && (payload.type === 'enter' || payload.type === 'over')
      if (payload.type === 'drop' && payload.paths.length) {
        void importPictures({ kind: 'paths', paths: payload.paths })
      }
    })
    if (mounted) detachDrag = remove
    else await remove()
  } catch (failure) {
    if (mounted) dropError.value = toolboxError(failure, '暂时无法接收拖入的图片。')
  }
}

async function act(operation: () => Promise<void>, fallback: string) {
  if (busy.value) return
  busy.value = true
  notice.value = ''
  failureMessage.value = ''
  failedFiles.value = []
  try {
    await operation()
  } catch (failure) {
    if (mounted) failureMessage.value = toolboxError(failure, fallback)
  } finally {
    if (mounted) busy.value = false
  }
}

function importPictures(source: PinImportSource) {
  return act(async () => {
    const result = await toolboxRequest<PinImportResult>('pin_import', { source })
    if (!mounted) return
    failedFiles.value = result.failed
    if (result.added) notice.value = `已贴出 ${result.added} 张图片。`
  }, '无法创建贴图。')
}

function updatePin(pinId: string, action: PinUpdateAction) {
  return act(async () => {
    try {
      const next = await toolboxRequest<PinSnapshot>('pin_update', { pinId, action })
      if (mounted) {
        pins.value = pins.value.map((current) =>
          current.pinId === pinId && current.revision <= next.revision ? next : current,
        )
      }
    } catch (failure) {
      if (mounted) void refresh()
      throw failure
    }
  }, '无法调整贴图。')
}

function closePin(pinId: string) {
  return toolboxRequest('pin_close', { pinId })
}

function managePin(pinId: string, action: PinManageAction) {
  return act(async () => {
    if (action === 'addToCollage') {
      await toolboxRequest('pin_manage', { pinId, action })
      return
    }
    const result = await output.run(() =>
      toolboxRequest<JobSnapshot<unknown>>('pin_manage', { pinId, action }),
    )
    if (!mounted || !result) return
    if (result.state === 'failed') throw result.error
    if (result.state !== 'succeeded') return
    if (action === 'copyAndClose') await closePin(pinId)
    if (mounted) notice.value = action === 'save' ? '已保存 PNG。' : '已复制图片。'
  }, '无法处理贴图。')
}

function openCollage() {
  return act(async () => {
    await toolboxRequest('collage_open')
  }, '无法打开拼图工作台。')
}

function displayOpacity(pin: PinSnapshot) {
  const opacity = pin.originalSize ? 100 : pin.opacity
  return pin.clickThrough ? Math.min(opacity, 50) : opacity
}

function retryList() {
  if (detachPins) void refresh()
  else void connectList()
}

onMounted(() => {
  if (!props.desktop) return
  mounted = true
  void connectList()
  void connectDrag()
})

onUnmounted(() => {
  mounted = false
  detachPins?.()
  if (detachDrag) void Promise.resolve(detachDrag()).catch(() => undefined)
})
</script>

<template>
  <section
    class="toolbox-paper pin-workspace"
    :class="{ 'is-dragging': dragging }"
    aria-label="桌面贴图管理"
  >
    <div class="pin-toolbar">
      <div class="pin-import-buttons">
        <button
          type="button"
          class="toolbox-button is-primary"
          :disabled="!desktop || busy"
          @click="importPictures({ kind: 'clipboard' })"
        >
          从剪贴板贴图
        </button>
        <button
          type="button"
          class="toolbox-button"
          :disabled="!desktop || busy"
          @click="importPictures({ kind: 'files' })"
        >
          打开图片
        </button>
      </div>
      <button
        type="button"
        class="toolbox-button"
        :disabled="!desktop || busy"
        @click="openCollage"
      >
        打开拼图工作台
      </button>
    </div>
    <p v-if="!desktop" class="toolbox-muted">请使用 Windows 桌面版贴图或拼图。</p>
    <template v-else>
      <p v-if="dropError" class="toolbox-warning" role="status">{{ dropError }}</p>
      <p v-else class="toolbox-muted">
        {{ dragging ? '松开鼠标，将图片贴到桌面。' : '拖入 PNG、JPEG 或 WebP 图片即可贴图。' }}
      </p>
      <p v-if="failureMessage" class="toolbox-warning" role="alert">{{ failureMessage }}</p>
      <p v-if="notice" class="toolbox-muted" role="status">{{ notice }}</p>
      <ul v-if="failedFiles.length" class="pin-errors toolbox-warning" aria-label="未能导入的图片">
        <li v-for="(file, index) in failedFiles" :key="index">
          {{ file.name }} · {{ file.message }}
        </li>
      </ul>

      <div class="pin-list-heading">
        <h2>桌面贴图</h2>
        <span class="toolbox-muted" aria-label="已打开的贴图数量">{{ pins.length }} / 12</span>
      </div>
      <div v-if="listingError" class="pin-error-row">
        <p class="toolbox-warning" role="alert">{{ listingError }}</p>
        <button type="button" class="toolbox-button" @click="retryList">重试</button>
      </div>
      <p v-else-if="loading" class="pin-list-empty toolbox-muted" role="status">正在读取贴图…</p>
      <p v-else-if="!pins.length" class="pin-list-empty toolbox-muted">当前没有桌面贴图。</p>
      <ul v-else class="pin-list" aria-label="当前贴图">
        <li v-for="pin in pins" :key="pin.pinId" class="pin-card">
          <div class="pin-card-main">
            <div class="pin-card-copy">
              <strong :title="pin.name">{{ pin.name }}</strong>
              <p class="toolbox-muted">
                #{{ pin.pinId }} · {{ pin.image.widthPx }} × {{ pin.image.heightPx }}
                <template v-if="pin.hidden"> · 已隐藏</template>
                <template v-if="pin.clickThrough"> · 穿透</template>
                <template v-if="pin.locked"> · 锁定</template>
              </p>
            </div>
            <div class="pin-card-actions">
              <button
                type="button"
                class="toolbox-button"
                :disabled="busy"
                @click="updatePin(pin.pinId, { kind: 'setHidden', value: !pin.hidden })"
              >
                {{ pin.hidden ? '显示' : '隐藏' }}
              </button>
              <button
                type="button"
                class="toolbox-button"
                :disabled="busy"
                @click="managePin(pin.pinId, 'addToCollage')"
              >
                加入拼图
              </button>
            </div>
          </div>
          <details class="pin-card-details">
            <summary>贴图设置</summary>
            <div class="pin-detail-content">
              <div class="pin-settings-row">
                <label>
                  <input
                    type="checkbox"
                    :checked="pin.alwaysOnTop"
                    :disabled="busy"
                    @change="
                      updatePin(pin.pinId, { kind: 'setAlwaysOnTop', value: !pin.alwaysOnTop })
                    "
                  />
                  置顶
                </label>
                <label>
                  <input
                    type="checkbox"
                    :checked="pin.locked"
                    :disabled="busy"
                    @change="updatePin(pin.pinId, { kind: 'setLocked', value: !pin.locked })"
                  />
                  锁定
                </label>
                <label>
                  <input
                    type="checkbox"
                    :checked="pin.clickThrough"
                    :disabled="busy"
                    @change="
                      updatePin(pin.pinId, { kind: 'setClickThrough', value: !pin.clickThrough })
                    "
                  />
                  鼠标穿透
                </label>
              </div>
              <div class="pin-settings-row">
                <label>
                  缩放
                  <select
                    :value="String(pin.originalSize ? 1 : pin.scale)"
                    :disabled="busy || pin.locked"
                    @change="
                      updatePin(pin.pinId, {
                        kind: 'setScale',
                        value: Number(($event.currentTarget as HTMLSelectElement).value),
                      })
                    "
                  >
                    <option
                      v-if="!pin.originalSize && !scaleOptions.includes(pin.scale)"
                      :value="String(pin.scale)"
                    >
                      {{ Math.round(pin.scale * 100) }}%
                    </option>
                    <option v-for="scale in scaleOptions" :key="scale" :value="String(scale)">
                      {{ Math.round(scale * 100) }}%
                    </option>
                  </select>
                </label>
                <label>
                  不透明度 {{ displayOpacity(pin) }}%
                  <input
                    type="range"
                    min="10"
                    max="100"
                    step="5"
                    :value="pin.opacity"
                    :disabled="busy"
                    @change="
                      updatePin(pin.pinId, {
                        kind: 'setOpacity',
                        value: Number(($event.currentTarget as HTMLInputElement).value),
                      })
                    "
                  />
                </label>
                <button
                  type="button"
                  class="toolbox-button"
                  :disabled="busy || pin.locked"
                  @click="updatePin(pin.pinId, { kind: 'fitToScreen' })"
                >
                  适应屏幕
                </button>
              </div>
              <div class="pin-settings-row">
                <button
                  type="button"
                  class="toolbox-button"
                  :disabled="busy"
                  @click="managePin(pin.pinId, 'copy')"
                >
                  复制图片
                </button>
                <button
                  type="button"
                  class="toolbox-button"
                  :disabled="busy"
                  @click="managePin(pin.pinId, 'save')"
                >
                  保存 PNG
                </button>
                <button
                  type="button"
                  class="toolbox-button"
                  :disabled="busy"
                  @click="managePin(pin.pinId, 'copyAndClose')"
                >
                  复制并关闭
                </button>
                <button
                  type="button"
                  class="toolbox-button"
                  :disabled="busy"
                  @click="
                    act(async () => {
                      await closePin(pin.pinId)
                    }, '无法关闭贴图。')
                  "
                >
                  关闭贴图
                </button>
              </div>
            </div>
          </details>
        </li>
      </ul>
    </template>
  </section>
</template>

<style scoped>
.pin-workspace {
  display: grid;
  max-width: 760px;
  gap: 10px;
}

.pin-workspace.is-dragging {
  outline: 2px dashed var(--primary-ink);
  outline-offset: -6px;
}

.pin-toolbar,
.pin-import-buttons,
.pin-list-heading,
.pin-card-main,
.pin-card-actions,
.pin-settings-row,
.pin-error-row {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
  align-items: center;
}

.pin-toolbar,
.pin-list-heading,
.pin-card-main {
  justify-content: space-between;
}

.pin-list-heading {
  padding-top: 8px;
  border-top: 1px solid var(--paper-edge);
}

.pin-errors,
.pin-list {
  display: grid;
  gap: 7px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.pin-list-empty {
  padding: 9px 0;
}

.pin-card {
  min-width: 0;
  padding: 8px 10px;
  border: 1px solid var(--paper-edge);
  border-radius: 9px;
  background: var(--paper-bright);
}

.pin-card-copy {
  min-width: min(180px, 100%);
  max-width: 100%;
  flex: 1;
}

.pin-card-copy strong {
  display: block;
  overflow: hidden;
  font-size: 14px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.pin-card-copy p,
.pin-list-heading span {
  font-variant-numeric: tabular-nums;
}

.pin-card-details {
  margin-top: 6px;
}

.pin-card-details summary {
  width: fit-content;
  color: var(--primary-ink);
  font-size: 13px;
  font-weight: 650;
  cursor: pointer;
}

.pin-detail-content {
  display: grid;
  gap: 8px;
  margin-top: 8px;
  padding-top: 8px;
  border-top: 1px solid var(--paper-edge);
}

.pin-settings-row {
  gap: 7px 12px;
}

.pin-settings-row label {
  display: inline-flex;
  flex-wrap: wrap;
  gap: 5px;
  align-items: center;
  font-size: 13px;
}

.pin-settings-row input {
  accent-color: var(--primary-ink);
}

.pin-settings-row input[type='range'] {
  width: 84px;
}

.pin-settings-row select {
  min-height: 28px;
  border: 1px solid var(--paper-edge);
  border-radius: 5px;
  background: var(--paper-bright);
  color: var(--ink);
  font: inherit;
}
</style>
