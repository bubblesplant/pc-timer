<script setup vapor lang="ts">
import type { Rect } from '../toolbox/toolboxApi'
import type {
  CaptureMediaAction,
  CaptureMediaMode,
  CaptureMediaSession,
  RecordAction,
  RecordingFormat,
  RecordingOptions,
  ScrollAxis,
} from './captureMedia'
import { computed, reactive } from 'vue'
import { toolboxError } from '../toolbox/toolboxApi'
import ToolboxIcon from '../toolbox/ToolboxIcon.vue'
import { defaultRecordingOptions, recordingFpsOptions } from './captureMedia'
import LongshotMap from './LongshotMap.vue'
import RecordingPreview from './RecordingPreview.vue'

const props = defineProps<{
  mode: CaptureMediaMode
  session: CaptureMediaSession | null
  axis: ScrollAxis
  selection: Rect | null
  action: CaptureMediaAction | null
  error: string
  pollError: string
  notice: string
  gifAvailable: boolean
  recordingOnly?: boolean
}>()

const emit = defineEmits<{
  finishLongshot: []
  startRecording: [options: RecordingOptions]
  control: [action: RecordAction]
  save: [format: RecordingFormat]
  back: []
  retry: []
}>()

const recordingOptions = reactive({ ...defaultRecordingOptions })
const longshot = computed(() =>
  props.session?.kind === 'longshot' ? props.session.snapshot : null,
)
const recording = computed(() =>
  props.session?.kind === 'recording' ? props.session.snapshot : null,
)
const showRecordingOptions = computed(
  () => recording.value?.state === 'prepared' && props.action !== 'start-recording',
)
const isRecording = computed(() => ['recording', 'paused'].includes(recording.value?.state ?? ''))
const recordingId = computed(() => {
  const clip = recording.value
  return clip?.state === 'ready' || clip?.state === 'saved' ? clip.recordingId : null
})
const backLabel = computed(() => {
  if (props.action === 'prepare-recording') return '取消录屏'
  if (
    recording.value &&
    ['recording', 'paused', 'finalizing', 'ready'].includes(recording.value.state)
  )
    return '放弃录屏'
  return props.recordingOnly ? '返回框选' : '返回截图'
})
const title = computed(() => {
  if (props.mode === 'recording') return '录屏'
  return props.axis === 'vertical' ? '纵向长截图' : '横向长截图'
})
const stopwatch = computed(() => {
  const total = Math.floor((recording.value?.elapsedMs ?? 0) / 1_000)
  const minutes = Math.floor(total / 60)
    .toString()
    .padStart(2, '0')
  const seconds = (total % 60).toString().padStart(2, '0')
  return `${minutes}:${seconds}`
})
const warning = computed(
  () =>
    props.error ||
    props.pollError ||
    (recording.value?.state === 'failed' && toolboxError(recording.value.error, '录制失败。')) ||
    '',
)
const status = computed(() => {
  if (warning.value) return warning.value
  if (props.action === 'return') return props.recordingOnly ? '正在返回框选…' : '正在恢复截图编辑…'
  if (props.action === 'finish') return '正在生成长图…'
  if (props.action === 'export-mp4') return '正在保存 MP4，请选取保存位置。'
  if (props.action === 'export-gif') return '正在导出 GIF，选取保存位置后，请等待转换完成。'
  if (props.action === 'stop' || recording.value?.state === 'finalizing') return '正在整理视频…'
  if (props.action === 'start-recording') return '正在启动录制，等待首帧…'
  if (props.notice) return props.notice
  if (!props.session) return props.mode === 'longshot' ? '正在连接桌面选区…' : '正在准备录屏选区…'
  const shot = longshot.value
  if (shot) {
    if (shot.match === 'limit') return '已达尺寸上限，可完成长图。'
    const vertical = props.axis === 'vertical'
    const direction = vertical ? '下' : '右'
    if (shot.match === 'unmatched')
      return `未拼上：回到小地图末段，向${direction}慢滚，留半屏重叠。`
    if (shot.match === 'added') return `已拼接，继续向${direction}慢滚。`
    const viewport = props.selection
    if (viewport && shot.viewportOffsetPx !== null) {
      const length = vertical ? shot.heightPx : shot.widthPx
      const viewportLength = vertical ? viewport.height : viewport.width
      if (shot.viewportOffsetPx < length - viewportLength)
        return `已回到拼接区域，向${direction}滚过末端。`
    }
    return `还没采到新画面，在框内向${direction}慢滚。`
  }
  if (recording.value?.state === 'prepared') return '选区已就绪，点击开始录制。仅画面，无声。'
  if (recording.value?.state === 'recording') return '录制中，仅录框内画面。'
  if (recording.value?.state === 'paused') return '录制已暂停，可以继续或停止。'
  const formats = props.gifAvailable ? 'MP4 或 GIF' : 'MP4'
  if (recording.value?.state === 'ready') return `录制已停止，可预览或保存 ${formats}。`
  if (recording.value?.state === 'saved') return `可继续保存为 ${formats}。`
  return '只录当前选区画面，不采集声音。'
})
</script>

<template>
  <section
    class="media-controls"
    :class="{
      'is-longshot': mode === 'longshot',
      'is-recording-panel': mode === 'recording',
      'has-recording-preview': recordingId !== null,
    }"
    :aria-label="title"
    :aria-busy="Boolean(action)"
  >
    <header class="media-header">
      <span class="media-badge" :class="{ 'is-recording': recording?.state === 'recording' }">
        <ToolboxIcon :name="mode === 'longshot' ? 'longshot' : 'video'" />
      </span>
      <strong>{{ title }}</strong>
      <span v-if="longshot" class="media-metric">
        {{ longshot.sections }} 段 · {{ longshot.widthPx }} × {{ longshot.heightPx }}
      </span>
      <span
        v-if="recording && recording.state !== 'prepared'"
        class="media-metric"
        :class="{ 'is-recording': recording.state === 'recording' }"
      >
        {{ stopwatch }} · 无声
      </span>
      <span v-else-if="mode === 'recording' && selection" class="media-metric">
        {{ selection.width }} × {{ selection.height }}
      </span>
      <label v-if="recording?.state === 'prepared'" class="recording-fps">
        帧率
        <select v-model.number="recordingOptions.fps" :disabled="Boolean(action)">
          <option v-for="fps in recordingFpsOptions" :key="fps" :value="fps">{{ fps }} FPS</option>
        </select>
      </label>
    </header>
    <div
      v-if="showRecordingOptions"
      class="recording-options"
      role="group"
      aria-label="鼠标录制选项"
    >
      <label>
        <input v-model="recordingOptions.showCursor" type="checkbox" :disabled="Boolean(action)" />
        录制鼠标
      </label>
      <label>
        <input v-model="recordingOptions.showClicks" type="checkbox" :disabled="Boolean(action)" />
        点击动画
      </label>
    </div>
    <p class="media-status" :class="{ 'toolbox-warning': warning }" role="status" :title="status">
      {{ status }}
    </p>
    <LongshotMap
      v-if="mode === 'longshot'"
      class="media-map"
      :snapshot="longshot"
      :selection="selection"
      :axis="axis"
      :paused="action === 'finish' || action === 'return'"
    />
    <RecordingPreview v-if="recordingId" :recording-id="recordingId" :busy="Boolean(action)" />
    <div v-if="session || mode === 'recording'" class="media-actions">
      <button
        v-if="longshot"
        type="button"
        class="toolbox-button is-primary"
        :disabled="Boolean(action)"
        @click="emit('finishLongshot')"
      >
        完成长图
      </button>
      <button
        v-if="mode === 'recording' && (!recording || recording.state === 'prepared')"
        type="button"
        class="toolbox-button is-primary"
        :disabled="!recording || Boolean(action)"
        @click="emit('startRecording', { ...recordingOptions })"
      >
        {{ action === 'start-recording' ? '启动中…' : '开始录制' }}
      </button>
      <template v-if="isRecording">
        <button
          type="button"
          class="toolbox-button is-primary recording-stop"
          :disabled="Boolean(action)"
          @click="emit('control', 'stop')"
        >
          停止录制
        </button>
        <button
          type="button"
          class="toolbox-button"
          :disabled="Boolean(action)"
          @click="emit('control', recording?.state === 'paused' ? 'resume' : 'pause')"
        >
          {{ recording?.state === 'paused' ? '继续' : '暂停' }}
        </button>
      </template>
      <template v-if="recordingId">
        <button
          type="button"
          class="toolbox-button is-primary"
          :disabled="Boolean(action)"
          @click="emit('save', 'mp4')"
        >
          保存 MP4
        </button>
        <button
          v-if="gifAvailable"
          type="button"
          class="toolbox-button"
          :disabled="Boolean(action)"
          @click="emit('save', 'gif')"
        >
          保存 GIF
        </button>
      </template>
      <button
        v-if="pollError"
        type="button"
        class="toolbox-button media-retry"
        :disabled="Boolean(action)"
        @click="emit('retry')"
      >
        重试
      </button>
      <button
        type="button"
        class="toolbox-button media-back"
        :disabled="
          (Boolean(action) && action !== 'start-recording' && action !== 'prepare-recording') ||
          recording?.state === 'finalizing'
        "
        @click="emit('back')"
      >
        {{ backLabel }}
      </button>
    </div>
  </section>
</template>

<style scoped>
.media-controls {
  display: grid;
  width: min(100%, 440px);
  max-height: 100%;
  gap: 4px;
  padding: 8px 12px;
  overflow: auto;
  border: 1px solid var(--paper-edge);
  border-radius: 10px;
  background: var(--paper-bright);
}

.media-header,
.media-actions {
  display: flex;
  gap: 7px;
  align-items: center;
}

.media-header {
  min-height: 26px;
  font-size: 14px;
}

.media-badge {
  display: grid;
  width: 25px;
  height: 25px;
  flex: none;
  place-items: center;
  border-radius: 7px;
  background: var(--bookmark);
  color: var(--primary-ink);
}

.media-badge.is-recording {
  background: var(--warning-surface);
}

.media-metric {
  margin-inline-start: auto;
  color: var(--muted-ink);
  font: 500 13px var(--numbers);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.media-badge.is-recording,
.media-metric.is-recording {
  color: var(--warning-ink);
}

.media-metric.is-recording {
  display: inline-flex;
  gap: 5px;
  align-items: center;
}

.media-metric.is-recording::before {
  box-sizing: border-box;
  width: 13px;
  height: 13px;
  flex: none;
  padding: 2px;
  border: 1px solid #d7354f;
  border-radius: 50%;
  background: #d7354f content-box;
  content: '';
}

@media (prefers-reduced-motion: no-preference) {
  .media-metric.is-recording::before {
    animation: recording-dot-pulse 1.2s ease-in-out infinite;
  }
}

@keyframes recording-dot-pulse {
  50% {
    background-color: #d7354f36;
  }
}

.media-status {
  display: -webkit-box;
  overflow: hidden;
  color: var(--muted-ink);
  font-size: 12px;
  -webkit-box-orient: vertical;
  -webkit-line-clamp: 2;
  overflow-wrap: anywhere;
}

.media-status.toolbox-warning {
  color: var(--warning-ink);
}

.media-actions {
  flex-wrap: wrap;
}

.media-actions .toolbox-button {
  min-height: 28px;
  font-size: 12px;
}

.media-back {
  margin-inline-start: auto;
}

.media-controls.is-recording-panel {
  width: 100%;
  min-width: 0;
  min-height: 0;
  height: 100%;
  grid-template-rows: auto minmax(0, 1fr) auto;
  grid-template-columns: minmax(0, 1fr);
  gap: 3px;
  padding: 4px 7px;
  overflow: auto;
  border-radius: 0;
}

.media-controls.is-recording-panel:has(.recording-options) {
  grid-template-rows: auto auto minmax(0, 1fr) auto;
}

.media-controls.has-recording-preview {
  grid-template-rows: auto auto minmax(0, 1fr) auto;
}

.has-recording-preview .media-status {
  max-height: 2.7em;
}

@media (min-height: 180px) {
  .media-controls.has-recording-preview {
    gap: 8px;
    padding: 10px;
  }
}

.is-recording-panel .media-header {
  flex-wrap: wrap;
  gap: 4px;
}

.recording-fps {
  display: inline-flex;
  flex: none;
  gap: 4px;
  align-items: center;
  color: var(--muted-ink);
  font-size: 12px;
  white-space: nowrap;
}

.recording-fps select {
  min-height: 25px;
  padding: 0 4px;
  border: 1px solid var(--paper-edge);
  border-radius: 7px;
  background: var(--paper);
  color: var(--ink);
  font: 600 12px var(--numbers);
}

.recording-options {
  display: flex;
  flex-wrap: wrap;
  gap: 2px 12px;
  align-items: center;
  color: var(--ink);
  font-size: 12px;
}

.recording-options label {
  display: inline-flex;
  min-height: 22px;
  gap: 5px;
  align-items: center;
  white-space: nowrap;
  cursor: pointer;
}

.recording-options input {
  width: 14px;
  height: 14px;
  margin: 0;
  accent-color: var(--primary-ink);
}

.is-recording-panel .media-status {
  display: block;
  min-height: 0;
  overflow: auto;
  line-height: 1.35;
  scrollbar-width: thin;
}

.is-recording-panel .media-actions {
  gap: 4px;
}

.is-recording-panel .media-actions .toolbox-button {
  min-height: 27px;
  padding: 3px 7px;
  white-space: nowrap;
}

.is-recording-panel .recording-stop {
  border-color: #96314e;
  background: #a33558;
  color: #fff;
}

.is-recording-panel .recording-stop:hover:not(:disabled) {
  background: #8d294b;
}

.media-controls.is-longshot {
  width: 100%;
  height: 100%;
  grid-template-areas: 'header' 'status' 'map' 'actions';
  grid-template-rows: auto auto minmax(0, 1fr) auto;
  grid-template-columns: minmax(0, 1fr);
  gap: 5px;
  padding: 7px;
  border-radius: 0;
  border-color: var(--paper-edge);
}

.is-longshot .media-header {
  grid-area: header;
  flex-wrap: wrap;
  gap: 3px 5px;
}

.is-longshot .media-metric {
  min-width: 0;
  flex-basis: 100%;
  margin-inline-start: 0;
  font-size: 12px;
  white-space: normal;
}

.is-longshot .media-status {
  min-height: 2.7em;
  grid-area: status;
  align-self: start;
  line-height: 1.35;
}

.is-longshot .media-map {
  grid-area: map;
}

.is-longshot .media-actions {
  display: grid;
  grid-area: actions;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 4px;
}

.is-longshot .media-actions .toolbox-button {
  min-width: 0;
  padding-inline: 4px;
}

.is-longshot .media-back {
  margin-inline-start: 0;
}

.is-longshot .media-retry {
  grid-row: 2;
  grid-column: 1 / -1;
}

@media (min-width: 240px) and (min-aspect-ratio: 4/3) {
  .media-controls.is-longshot {
    grid-template-areas: 'header map' 'status map' 'actions map';
    grid-template-rows: auto minmax(0, 1fr) auto;
    grid-template-columns: minmax(129px, 4fr) minmax(0, 3fr);
    column-gap: 8px;
  }

  .is-longshot .media-actions {
    display: flex;
  }
}

@media (max-height: 114px) {
  .media-controls.is-longshot {
    gap: 3px;
    padding: 4px;
  }

  .is-longshot .media-status {
    min-height: 0;
    -webkit-line-clamp: 1;
  }

  .is-longshot .media-metric {
    flex-basis: auto;
  }
}

@media (max-height: 104px) {
  .is-longshot .media-metric {
    display: none;
  }
}

@media (max-height: 74px) {
  .is-longshot .media-status {
    display: none;
  }
}
</style>
