<script setup vapor lang="ts">
import type { ImageRef } from '../toolbox/toolboxApi'
import type { useCaptureWorkspace } from './useCaptureWorkspace'
import { computed, ref } from 'vue'
import ToolboxIcon from '../toolbox/ToolboxIcon.vue'
import CaptureThumbnail from './CaptureThumbnail.vue'
import ImageEditor from './ImageEditor.vue'

const props = defineProps<{
  desktop: boolean
  controller: ReturnType<typeof useCaptureWorkspace>
}>()
const tabs = [
  { name: 'edit', label: '截图标注', detail: '' },
  { name: 'longshot', label: '长截图', detail: '滚动拼接、裁剪与超长保存将在第二批交付。' },
  { name: 'record', label: '录屏', detail: '区域录像、声音来源、回放和媒体导出将在第二批交付。' },
  {
    name: 'history',
    label: '历史',
    detail: '截图内容和选区的独立历史将在第二批交付。此页暂不读取磁盘记录。',
  },
] as const

const active = ref<(typeof tabs)[number]['name']>('edit')
const planned = computed(() => tabs.find((tab) => tab.name === active.value))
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
  <nav class="capture-tabs" aria-label="截图录屏工具">
    <button
      v-for="tab in tabs"
      :key="tab.name"
      type="button"
      :aria-current="active === tab.name ? 'page' : undefined"
      @click="active = tab.name"
    >
      {{ tab.label }}
    </button>
  </nav>

  <template v-if="active === 'edit'">
    <section class="toolbox-paper capture-workspace" aria-label="截图工作区">
      <div class="capture-workspace-head">
        <div>
          <h2>截图标注</h2>
          <p class="toolbox-muted">框选屏幕区域，在原图上标注或识字。</p>
        </div>
        <button
          type="button"
          class="toolbox-button is-primary"
          :disabled="!canBegin"
          @click="begin"
        >
          <ToolboxIcon name="capture" />{{ busy ? '截图进行中…' : '新建截图' }}
        </button>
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
        @edit="applyEdit"
        @close="selected = null"
      />
      <div v-else class="capture-empty">
        <div class="capture-empty-mark"><ToolboxIcon name="capture" /></div>
        <strong>等待一张截图</strong>
        <p v-if="!desktop">这是网页预览。请打开 Windows 桌面版截图。</p>
        <p v-else-if="loading">正在检查本机截图能力…</p>
        <p v-else-if="busy">请在桌面选区中完成或取消截图。</p>
        <p v-else-if="ready && !canBegin">
          {{ capabilities?.disabledReasons.capture || '当前设备不支持区域截图。' }}
        </p>
        <p v-else>点击「新建截图」，拖出要保留的区域。</p>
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

  <section v-else class="toolbox-paper toolbox-planned" :aria-label="planned?.label">
    <strong>计划中</strong>
    <h2>{{ planned?.label }}</h2>
    <p class="toolbox-muted">{{ planned?.detail }}</p>
  </section>
</template>

<style scoped>
.capture-tabs {
  display: flex;
  max-width: 100%;
  gap: clamp(3px, 1.5vw, 15px);
  margin-bottom: 12px;
  padding-inline: 2px;
  overflow-x: auto;
  border-bottom: 1px solid #d8bed8;
}

.capture-tabs button {
  position: relative;
  min-height: 39px;
  flex: 0 0 auto;
  padding: 5px clamp(7px, 1.8vw, 18px);
  border: 0;
  border-bottom: 2px solid transparent;
  border-radius: 9px 9px 0 0;
  background: transparent;
  color: var(--ink);
  font-size: 14px;
  font-weight: 640;
  white-space: nowrap;
}

.capture-tabs button[aria-current='page'] {
  padding-left: clamp(16px, 3vw, 26px);
  border-color: #aa79c8;
  background: var(--bookmark);
  font-weight: 730;
}

.capture-tabs button[aria-current='page']::before {
  position: absolute;
  top: 0;
  left: 7px;
  width: 7px;
  height: 12px;
  background: #cb887f;
  clip-path: polygon(0 0, 100% 0, 100% 100%, 50% 73%, 0 100%);
  content: '';
}

.capture-tabs button:focus-visible {
  outline-offset: -4px;
}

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

.retry {
  justify-self: start;
}

.capture-empty {
  display: grid;
  min-height: clamp(172px, 38vh, 390px);
  gap: 7px;
  place-content: center;
  justify-items: center;
  padding: 14px;
  border: 1px solid #ded1eb;
  border-radius: 10px;
  background:
    linear-gradient(0deg, #c1a5d40a 1px, transparent 1px) 0 0 / 23px 23px,
    linear-gradient(90deg, #c1a5d40a 1px, transparent 1px) 0 0 / 23px 23px,
    radial-gradient(ellipse at 38% 18%, #f9f3ff, #e9e2f1 80%);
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
  border: 1px solid #d6c3e8;
  border-radius: 12px;
  background: #fff8;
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
  border: 1px solid #d7c4dc;
  border-radius: 7px;
  background: #f5ebf9;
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
