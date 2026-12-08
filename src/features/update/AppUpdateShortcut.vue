<script setup vapor lang="ts">
import type { UpdateController } from './useAppUpdate'
import { computed } from 'vue'
import { useUpdateShortcut } from './useUpdateShortcut'

const props = defineProps<{ controller: UpdateController }>()
const { state, activate } = useUpdateShortcut(props.controller)
const {
  available,
  pending,
  installProgress,
  downloadPercent,
  downloadBytesPerSecond,
  actionError,
} = props.controller

const rateUnits = ['B/s', 'KB/s', 'MB/s', 'GB/s']
const rateFormat = new Intl.NumberFormat('zh-CN', { maximumFractionDigits: 1 })

const busyLabel = computed(() => {
  if (state.value === 'verifying') return '校验签名…'
  if (state.value === 'installing') return '安装中…'
  if (state.value !== 'downloading') return ''
  const bytesPerSecond = downloadBytesPerSecond.value
  if (bytesPerSecond === null) return installProgress.value ? '测速中…' : '准备下载…'
  let rate = bytesPerSecond
  let unit = 0
  while (rate >= 1000 && unit < rateUnits.length - 1) {
    rate /= 1000
    unit += 1
  }
  return `${rateFormat.format(rate)} ${rateUnits[unit]}`
})

const percent = computed(() => (state.value === 'downloading' ? downloadPercent.value : undefined))
const label = computed(() => {
  if (state.value === 'restart') return '重启更新'
  if (state.value === 'portable') return pending.value === 'downloads' ? '正在打开…' : '下载便携版'
  return actionError.value ? '重试下载' : '下载更新'
})
const hint = computed(() => {
  const version = available.value?.version
  if (state.value === 'restart') return `v${version} 已下载并通过校验，点击安装并重启`
  if (state.value === 'downloading') {
    return `正在下载 v${version}${percent.value === undefined ? '' : ` · ${percent.value}%`}`
  }
  if (state.value === 'portable') return `前往官方下载 v${version} 便携版`
  if (busyLabel.value) return busyLabel.value
  return `发现新版本 v${version}，点击下载`
})

function handleClick(event: MouseEvent) {
  if (event.detail <= 1) void activate()
}
</script>

<template>
  <div v-if="state" class="update-shortcut">
    <div v-if="busyLabel" class="update-capsule update-capsule-busy" :title="hint">
      <span
        class="update-ring"
        :data-indeterminate="percent === undefined"
        :role="state === 'downloading' ? 'progressbar' : undefined"
        :aria-label="state === 'downloading' ? '更新下载进度' : undefined"
        :aria-valuenow="percent"
      >
        <svg viewBox="0 0 24 24" fill="none" aria-hidden="true">
          <circle class="update-ring-track" cx="12" cy="12" r="10.5" />
          <circle
            v-if="percent !== 0"
            class="update-ring-arc"
            cx="12"
            cy="12"
            r="10.5"
            pathLength="100"
            :stroke-dashoffset="percent === undefined ? 0 : 100 - percent"
          />
        </svg>
        <span v-if="percent !== undefined" aria-hidden="true">{{ percent }}%</span>
      </span>
      <span :role="state === 'downloading' ? undefined : 'status'">{{ busyLabel }}</span>
    </div>
    <button
      v-else
      class="update-capsule update-capsule-action"
      :class="{ 'update-capsule-ready': state === 'restart' }"
      type="button"
      :disabled="Boolean(pending)"
      :title="hint"
      @click="handleClick"
    >
      <svg viewBox="0 0 24 24" fill="none" aria-hidden="true">
        <path v-if="state === 'restart'" d="M20 4v6h-6m6 0a8 8 0 1 0 0 4" />
        <path v-else d="M12 3v11m-4-4 4 4 4-4M5 16v4h14v-4" />
      </svg>
      {{ label }}
    </button>
    <p v-if="actionError" class="update-shortcut-feedback" role="alert">{{ actionError }}</p>
  </div>
</template>

<style scoped>
.update-shortcut {
  position: relative;
  margin-inline-end: 7px;
}

.update-capsule {
  display: flex;
  min-height: 30px;
  gap: 5px;
  align-items: center;
  justify-content: center;
  padding: 0 10px;
  border: 1px solid var(--bookmark);
  border-radius: 999px;
  background: color-mix(in srgb, var(--bookmark) 54%, var(--paper-bright));
  color: var(--primary-ink);
  font-size: 12px;
  font-weight: 700;
  white-space: nowrap;
}

.update-capsule-ready {
  border-color: color-mix(in srgb, var(--primary-ink) 35%, var(--bookmark));
  background: var(--bookmark);
}

.update-capsule-action:not(:disabled):hover {
  background: color-mix(in srgb, var(--bookmark) 78%, var(--primary-ink));
  color: var(--ink);
}

.update-capsule-action svg {
  width: 15px;
  height: 15px;
  stroke: currentColor;
  stroke-width: 1.8;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.update-capsule-busy {
  min-width: 112px;
  justify-content: flex-start;
  padding-inline: 3px 10px;
  font-variant-numeric: tabular-nums;
}

.update-ring {
  display: grid;
  width: 25px;
  height: 25px;
  flex: none;
  place-items: center;
  font-size: 8px;
}

.update-ring > * {
  grid-area: 1 / 1;
}

.update-ring svg {
  width: 100%;
  height: 100%;
  stroke-width: 1.8;
  transform: rotate(-90deg);
}

.update-ring-track {
  stroke: color-mix(in srgb, currentColor 19%, transparent);
}

.update-ring-arc {
  stroke: currentColor;
  stroke-dasharray: 100 100;
  stroke-linecap: round;
  transition: stroke-dashoffset 150ms linear;
}

.update-ring[data-indeterminate='true'] svg {
  animation: update-ring-spin 1.3s linear infinite;
}

.update-ring[data-indeterminate='true'] .update-ring-arc {
  stroke-dasharray: 24 100;
  transition: none;
}

.update-shortcut-feedback {
  position: absolute;
  z-index: 2;
  inset-block-start: calc(100% + 4px);
  inset-inline-end: 0;
  width: max-content;
  max-width: min(300px, calc(100vw - 150px));
  padding: 7px 10px;
  border: 1px solid var(--paper-edge);
  border-radius: 8px;
  background: var(--paper-bright);
  color: #853c52;
  font-size: 12px;
  overflow-wrap: anywhere;
}

@keyframes update-ring-spin {
  to {
    transform: rotate(270deg);
  }
}

@media (prefers-reduced-motion: reduce) {
  .update-ring[data-indeterminate='true'] svg {
    animation: none;
  }

  .update-ring-arc {
    transition: none;
  }
}
</style>
