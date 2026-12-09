<script setup vapor lang="ts">
import type { ImageRef } from '../toolbox/toolboxApi'
import type { useCaptureWorkspace } from './useCaptureWorkspace'
import ToolboxIcon from '../toolbox/ToolboxIcon.vue'
import CaptureThumbnail from './CaptureThumbnail.vue'
import ImageEditor from './ImageEditor.vue'

const props = defineProps<{
  desktop: boolean
  controller: ReturnType<typeof useCaptureWorkspace>
}>()
const emit = defineEmits<{ translate: [text: string] }>()
const {
  capabilities,
  entries,
  selected,
  image,
  busy,
  canBegin,
  loading,
  ready,
  error,
  connect,
  begin,
  update,
} = props.controller

function applyEdit(next: ImageRef) {
  if (selected.value) update(selected.value, next)
}
</script>

<template>
  <section class="toolbox-paper capture-workspace" aria-label="截图工作区">
    <div class="capture-workspace-head">
      <div>
        <h2>截图与录屏</h2>
        <p class="toolbox-muted">拖出选区即可截图标注，或用「框选录屏」只录指定区域。</p>
      </div>
      <div class="capture-workspace-actions" role="group" aria-label="新建桌面选区">
        <button
          type="button"
          class="toolbox-button"
          :disabled="!canBegin"
          @click="begin('recording')"
        >
          <ToolboxIcon name="video" />框选录屏
        </button>
        <button
          type="button"
          class="toolbox-button is-primary"
          :disabled="!canBegin"
          @click="begin()"
        >
          <ToolboxIcon name="capture" />{{ busy ? '选区进行中…' : '新建截图' }}
        </button>
      </div>
    </div>
    <p v-if="error" class="toolbox-warning" role="alert">{{ error }}</p>
    <button
      v-if="desktop && !ready && error"
      type="button"
      class="toolbox-button retry"
      :disabled="loading"
      @click="connect"
    >
      重新连接
    </button>
    <ImageEditor
      v-if="image && selected"
      :key="selected"
      :image="image"
      :languages="capabilities?.ocrLanguages"
      :png-supported="
        capabilities
          ? capabilities.imageFormats.some((format) => format.toLowerCase() === 'png')
          : true
      "
      :ocr-unavailable="capabilities?.disabledReasons.ocr"
      :allow-translation="desktop"
      :allow-collage="desktop"
      @edit="applyEdit"
      @close="selected = null"
      @translate="emit('translate', $event)"
    />
    <div v-else class="capture-empty">
      <div class="capture-empty-mark"><ToolboxIcon name="capture" /></div>
      <strong>等待一张截图</strong>
      <p v-if="!desktop">这是网页预览。请打开 Windows 桌面版截图。</p>
      <p v-else-if="loading">正在检查本机截图能力…</p>
      <p v-else-if="busy">请在桌面选区中完成或取消当前操作。</p>
      <p v-else-if="ready && !canBegin">
        {{ capabilities?.disabledReasons.capture || '当前设备不支持区域截图。' }}
      </p>
      <p v-else>按截图快捷键，或点击「新建截图」。</p>
    </div>
  </section>

  <section class="toolbox-paper recent-captures" aria-label="最近截图">
    <div class="recent-label">
      <h2>最近截图</h2>
      <p class="toolbox-muted">仅本次打开期间</p>
    </div>
    <div v-if="entries.length" class="capture-filmstrip">
      <button
        v-for="(entry, index) in entries"
        :key="entry.sessionId"
        type="button"
        :aria-label="`查看最近截图 ${index + 1}，${entry.image.widthPx} × ${entry.image.heightPx}`"
        :aria-pressed="selected === entry.sessionId"
        @click="selected = entry.sessionId"
      >
        <CaptureThumbnail :image="entry.image" />
      </button>
    </div>
    <p v-else class="toolbox-muted">还没有已完成的截图</p>
  </section>
</template>

<style scoped>
.capture-workspace {
  display: grid;
  gap: 10px;
}

.capture-workspace-head {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
  justify-content: space-between;
}

.capture-workspace-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
}

.retry {
  justify-self: start;
}

.capture-empty {
  --grid-line: color-mix(in srgb, var(--primary-ink) 7%, transparent);
  display: grid;
  min-height: clamp(172px, 38vh, 390px);
  gap: 7px;
  place-content: center;
  justify-items: center;
  padding: 14px;
  border: 1px solid var(--paper-edge);
  border-radius: 10px;
  background:
    linear-gradient(0deg, var(--grid-line) 1px, transparent 1px) 0 0 / 23px 23px,
    linear-gradient(90deg, var(--grid-line) 1px, transparent 1px) 0 0 / 23px 23px,
    radial-gradient(ellipse at 38% 18%, var(--paper), var(--paper-recessed) 80%);
  color: var(--ink);
  text-align: center;
}

.capture-empty p {
  color: var(--muted-ink);
  font-size: 13px;
}

.capture-empty-mark {
  display: grid;
  width: 56px;
  height: 50px;
  place-items: center;
  border: 1px solid var(--control-edge);
  border-radius: 12px;
  background: var(--paper-bright);
  color: var(--primary-ink);
  transform: rotate(-5deg);
}

.capture-empty-mark svg {
  width: 27px;
  height: 27px;
}

.recent-captures {
  display: grid;
  grid-template-columns: auto minmax(0, 1fr);
  gap: 13px;
  align-items: center;
  margin-top: 14px;
}

.recent-label {
  padding-right: 12px;
  border-right: 1px solid var(--paper-edge);
}

.capture-filmstrip {
  display: flex;
  gap: 9px;
  padding: 4px;
  overflow-x: auto;
}

.capture-filmstrip button {
  display: grid;
  width: 100px;
  height: 63px;
  flex: none;
  place-items: center;
  padding: 3px;
  overflow: hidden;
  border: 1px solid var(--paper-edge);
  border-radius: 7px;
  background: var(--hover-surface);
  color: var(--primary-ink);
}

.capture-filmstrip button[aria-pressed='true'] {
  outline: 2px solid var(--primary-ink);
  outline-offset: 1px;
}

.capture-filmstrip :deep(img) {
  width: 100%;
  height: 100%;
  object-fit: cover;
  border-radius: 4px;
}

@media (max-width: 500px) {
  .recent-captures {
    grid-template-columns: minmax(0, 1fr);
    gap: 6px;
  }

  .recent-label {
    border-right: 0;
  }
}
</style>
