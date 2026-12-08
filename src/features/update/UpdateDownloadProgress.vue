<script setup vapor lang="ts">
import type { UpdateProgressEvent } from './useAppUpdate'
import { computed } from 'vue'

const props = defineProps<{
  progress: UpdateProgressEvent | null
  percent?: number
  bytesPerSecond: number | null
}>()

const sizeUnits = ['B', 'KB', 'MB', 'GB']
const sizeFormat = new Intl.NumberFormat('zh-CN', { maximumFractionDigits: 1 })
const phaseLabel = {
  preparing: '正在准备下载…',
  downloading: '正在下载更新…',
  verifying: '正在校验更新签名…',
  installing: '正在启动安装程序…',
}

function formatBytes(bytes: number) {
  let size = bytes
  let unit = 0
  while (size >= 1000 && unit < sizeUnits.length - 1) {
    size /= 1000
    unit += 1
  }
  return `${sizeFormat.format(size)} ${sizeUnits[unit]}`
}

const phase = computed(() => props.progress?.phase ?? 'preparing')
const transferring = computed(() => phase.value === 'preparing' || phase.value === 'downloading')
const indeterminate = computed(() => transferring.value && props.percent === undefined)
const ringLabel = computed(() => {
  if (!transferring.value) return '✓'
  return props.percent === undefined ? '…' : `${props.percent}%`
})
const ringOffset = computed(() =>
  transferring.value && props.percent !== undefined ? 100 - props.percent : 0,
)
const downloadSize = computed(() => {
  if (props.progress?.phase !== 'downloading') return ''
  const { downloadedBytes, totalBytes } = props.progress
  const size = `已下载 ${formatBytes(downloadedBytes)}`
  return totalBytes !== null && props.percent !== undefined
    ? `${size} / ${formatBytes(totalBytes)}`
    : size
})
</script>

<template>
  <div class="update-transfer">
    <div
      class="update-transfer-ring"
      :role="transferring ? 'progressbar' : undefined"
      :aria-label="transferring ? '更新下载进度' : undefined"
      :aria-valuenow="transferring ? percent : undefined"
      :data-indeterminate="indeterminate"
    >
      <svg viewBox="0 0 100 100" fill="none" aria-hidden="true">
        <circle class="update-transfer-track" cx="50" cy="50" r="44" />
        <circle
          v-if="percent !== 0 || !transferring"
          class="update-transfer-arc"
          cx="50"
          cy="50"
          r="44"
          pathLength="100"
          :stroke-dashoffset="ringOffset"
        />
      </svg>
      <span aria-hidden="true">{{ ringLabel }}</span>
    </div>
    <div class="update-transfer-details">
      <p class="update-transfer-phase" role="status">{{ phaseLabel[phase] }}</p>
      <template v-if="transferring">
        <p v-if="bytesPerSecond !== null" class="update-transfer-speed">
          {{ formatBytes(bytesPerSecond) }}/s
        </p>
        <p v-else class="update-transfer-meta">
          {{ phase === 'preparing' ? '等待下载服务器响应' : '正在计算下载速度…' }}
        </p>
        <p v-if="downloadSize" class="update-transfer-meta">{{ downloadSize }}</p>
      </template>
      <p v-else class="update-transfer-meta">
        {{ phase === 'verifying' ? '下载完成，校验通过后会开始安装。' : '应用即将退出。' }}
      </p>
    </div>
  </div>
</template>

<style scoped>
.update-transfer {
  display: grid;
  grid-template-columns: 78px minmax(0, 1fr);
  min-height: 104px;
  gap: clamp(9px, 3vw, 16px);
  align-items: center;
  padding: 12px;
  border: 1px solid var(--bookmark);
  border-radius: 12px;
  background: color-mix(in srgb, var(--bookmark) 26%, var(--paper-bright));
}

.update-transfer-ring {
  display: grid;
  aspect-ratio: 1;
  place-items: center;
  color: var(--primary-ink);
  font-family: var(--numbers);
  font-size: 24px;
  font-weight: 700;
  font-variant-numeric: tabular-nums;
}

.update-transfer-ring > * {
  grid-area: 1 / 1;
}

.update-transfer-ring svg {
  width: 100%;
  height: 100%;
  stroke-width: 6;
  transform: rotate(-90deg);
}

.update-transfer-track {
  stroke: var(--bookmark);
}

.update-transfer-arc {
  stroke-dasharray: 100 100;
  transition: stroke-dashoffset 150ms linear;
}

.update-transfer-ring[data-indeterminate='true'] svg {
  animation: update-transfer-spin 1.4s linear infinite;
}

.update-transfer-ring[data-indeterminate='true'] .update-transfer-arc {
  stroke-dasharray: 24 100;
  transition: none;
}

.update-transfer-details {
  min-width: 0;
}

.update-transfer-phase {
  font-size: 14px;
  font-weight: 700;
}

.update-transfer-speed {
  color: var(--primary-ink);
  font-family: var(--numbers);
  font-size: 19px;
  font-weight: 700;
  font-variant-numeric: tabular-nums;
  line-height: 1.25;
}

.update-transfer-meta {
  color: var(--muted-ink);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
  overflow-wrap: anywhere;
}

@keyframes update-transfer-spin {
  to {
    transform: rotate(270deg);
  }
}

@media (prefers-reduced-motion: reduce) {
  .update-transfer-ring[data-indeterminate='true'] svg {
    animation: none;
  }

  .update-transfer-arc {
    transition: none;
  }
}
</style>
