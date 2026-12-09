<script setup vapor lang="ts">
import type { useMouseMacro } from './useMouseMacro'
import { computed, nextTick, useTemplateRef } from 'vue'
import { maximumRepeats, preparationSeconds } from './useMouseMacro'

const props = defineProps<{
  desktop: boolean
  controller: ReturnType<typeof useMouseMacro>
  clickerRunning: boolean
}>()

const {
  ready,
  connecting,
  connectionError,
  error,
  phase,
  recording,
  playback,
  notice,
  repeatInput,
  repeats,
  secondsRemaining,
  starting,
  active,
  stopping,
  canRecord,
  canPlay,
  canStop,
  connect,
  record,
  play,
  stop,
} = props.controller

const recordControl = useTemplateRef<HTMLButtonElement>('record-control')
const durationFormat = new Intl.NumberFormat('zh-CN', { maximumFractionDigits: 1 })

const activity = computed(() => {
  switch (phase.value) {
    case 'armingRecord':
      return secondsRemaining.value
        ? `请切到目标窗口，${secondsRemaining.value} 秒后开始录制。`
        : '即将开始录制。'
    case 'recording':
      return '录制中'
    case 'armingPlay':
      return secondsRemaining.value
        ? `请确认目标窗口已就绪，${secondsRemaining.value} 秒后开始播放。`
        : '即将开始播放。'
    case 'playing':
      return playback.value
        ? `正在播放第 ${playback.value.iteration} / ${playback.value.repeats} 次`
        : '播放中'
    case 'stopping':
      return '停止中…'
    case 'idle':
      if (!ready.value && !connectionError.value) return '正在读取鼠标录制状态…'
      return error.value ? '' : notice.value
  }
})

const stopLabel = computed(() => {
  if (stopping.value) return '停止中…'
  if (phase.value === 'armingRecord' || phase.value === 'armingPlay') return '取消倒计时'
  return phase.value === 'recording' ? '停止录制' : '停止播放'
})

async function runAction(action: () => Promise<void>, event: MouseEvent) {
  const restoreFocus = document.activeElement === event.currentTarget
  await action()
  if (restoreFocus) {
    await nextTick()
    if (document.hasFocus() && document.activeElement === document.body) {
      recordControl.value?.focus({ preventScroll: true })
    }
  }
}
</script>

<template>
  <section class="toolbox-paper mouse-macro-panel" aria-labelledby="mouse-macro-heading">
    <h2 id="mouse-macro-heading">鼠标录制</h2>
    <p v-if="!desktop" class="toolbox-muted">请在 Windows 桌面版录制和播放鼠标操作。</p>
    <template v-else>
      <p v-if="!active" class="toolbox-muted">
        记录鼠标移动、点击、拖动和滚轮。录制和播放前有 {{ preparationSeconds }} 秒准备时间。
      </p>

      <p :class="active ? 'mouse-macro-status' : 'toolbox-muted'" role="status">{{ activity }}</p>
      <p v-if="active" class="toolbox-muted">在任何窗口按 <kbd>Esc</kbd> 停止。</p>
      <p v-else-if="clickerRunning" class="toolbox-muted">请先停止鼠标连点。</p>

      <p v-if="recording" class="mouse-macro-recording">
        <span>
          最近录制 {{ durationFormat.format(recording.durationMs / 1000) }} 秒，{{
            recording.eventCount
          }}
          个动作
        </span>
        <span class="toolbox-muted">保留至退出工具箱</span>
      </p>
      <p v-else-if="ready && !active" class="toolbox-muted">还没有录制。</p>

      <div class="mouse-macro-actions">
        <button
          ref="record-control"
          class="toolbox-button"
          :class="{ 'is-primary': active || !recording }"
          type="button"
          :disabled="active ? !canStop : !canRecord || clickerRunning"
          @click="runAction(active ? stop : record, $event)"
        >
          {{ active ? stopLabel : starting === 'record' ? '准备中…' : '开始录制' }}
        </button>
        <div class="mouse-macro-playback">
          <label class="toolbox-muted mouse-macro-repeats">
            播放次数
            <input
              v-model="repeatInput"
              type="text"
              inputmode="numeric"
              maxlength="3"
              :disabled="!canRecord || clickerRunning"
              :aria-invalid="repeats === null"
              :aria-describedby="repeats === null ? 'mouse-macro-repeat-error' : undefined"
            />
          </label>
          <button
            class="toolbox-button"
            :class="{ 'is-primary': !active && recording }"
            type="button"
            :disabled="!canPlay || clickerRunning"
            @click="runAction(play, $event)"
          >
            {{ starting === 'play' ? '准备中…' : '开始播放' }}
          </button>
        </div>
      </div>
      <p v-if="repeats === null" id="mouse-macro-repeat-error" class="toolbox-warning">
        请输入 1–{{ maximumRepeats }} 之间的整数。
      </p>
      <div v-if="error" class="mouse-macro-error">
        <p class="toolbox-warning" role="alert">{{ error }}</p>
        <button
          v-if="connectionError"
          class="toolbox-button"
          type="button"
          :disabled="connecting"
          @click="connect"
        >
          重试
        </button>
      </div>
    </template>
  </section>
</template>

<style scoped>
.mouse-macro-panel {
  display: grid;
  gap: 6px;
  margin-top: 12px;
}

.mouse-macro-panel > p {
  margin-top: 0;
}

.mouse-macro-panel [role='status']:empty {
  position: absolute;
}

.mouse-macro-status,
.mouse-macro-recording {
  font-size: 13px;
  font-weight: 650;
}

.mouse-macro-recording {
  display: flex;
  flex-wrap: wrap;
  gap: 2px 10px;
  align-items: baseline;
  font-variant-numeric: tabular-nums;
}

.mouse-macro-recording .toolbox-muted {
  font-weight: 400;
}

.mouse-macro-panel kbd {
  padding: 1px 4px;
  border: 1px solid var(--paper-edge);
  border-radius: 4px;
  background: var(--paper-bright);
  color: var(--ink);
  font: inherit;
  font-weight: 650;
}

.mouse-macro-actions,
.mouse-macro-playback,
.mouse-macro-repeats,
.mouse-macro-error {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  align-items: center;
}

.mouse-macro-actions {
  justify-content: space-between;
  margin-top: 5px;
}

.mouse-macro-repeats input {
  width: 52px;
  height: 34px;
  padding: 4px 6px;
  border: 1px solid var(--control-edge);
  border-radius: 7px;
  background: var(--paper-bright);
  color: var(--ink);
  text-align: center;
  font-variant-numeric: tabular-nums;
}

.mouse-macro-repeats input:disabled {
  opacity: 0.6;
}

.mouse-macro-repeats input[aria-invalid='true'] {
  border-color: var(--warning-edge);
}
</style>
