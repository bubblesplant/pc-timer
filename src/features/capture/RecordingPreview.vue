<script setup vapor lang="ts">
import { useTemplateRef, watch } from 'vue'
import { useRecordingPreview } from './useRecordingPreview'

const props = defineProps<{ recordingId: string; busy: boolean }>()
const { preview, retry, playbackFailed } = useRecordingPreview(() => props.recordingId)
const player = useTemplateRef<HTMLVideoElement>('player')

watch(
  player,
  (element, _previous, cleanup) => {
    if (!element) return
    cleanup(() => {
      element.pause()
      element.removeAttribute('src')
      element.load()
    })
  },
  { flush: 'post' },
)

function handlePlaybackError(event: Event) {
  if (event.currentTarget === player.value) playbackFailed()
}
</script>

<template>
  <div class="recording-preview">
    <video
      v-if="preview.state === 'ready'"
      ref="player"
      crossorigin="anonymous"
      :src="preview.url"
      controls
      controlslist="nodownload noremoteplayback"
      playsinline
      preload="metadata"
      aria-label="录屏预览"
      @error="handlePlaybackError"
    >
      当前窗口不支持视频预览。
    </video>
    <div v-else class="preview-message">
      <p v-if="preview.state === 'loading'" role="status">正在加载录屏预览…</p>
      <template v-else>
        <p role="alert">{{ preview.message }} 仍可直接保存。</p>
        <button type="button" class="toolbox-button" :disabled="busy" @click="retry">
          重试预览
        </button>
      </template>
    </div>
  </div>
</template>

<style scoped>
.recording-preview {
  display: grid;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
  border: 1px solid var(--paper-edge);
  border-radius: 8px;
  background: var(--paper);
}

.recording-preview video {
  display: block;
  width: 100%;
  height: 100%;
  min-width: 0;
  min-height: 0;
  object-fit: contain;
}

.preview-message {
  display: flex;
  min-height: 0;
  flex-wrap: wrap;
  justify-content: center;
  align-items: center;
  gap: 2px 8px;
  padding-inline: 6px;
  overflow: auto;
  background: var(--paper);
  color: var(--muted-ink);
  font-size: 12px;
  text-align: center;
}

.preview-message .toolbox-button {
  min-height: 24px;
  padding: 2px 7px;
  font-size: 12px;
}
</style>
