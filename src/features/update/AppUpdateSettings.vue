<script setup vapor lang="ts">
import type { UpdateController } from './useAppUpdate'
import { computed } from 'vue'

const props = defineProps<{ desktop: boolean; controller: UpdateController }>()
const {
  info,
  available,
  autoCheck,
  schedulingAutoCheck,
  checked,
  pending,
  installProgress,
  downloadPercent,
  error,
  preferenceWarning,
  canCheck,
  canInstall,
  setAutoCheck,
  checkNow,
  install,
  openDownloads,
} = props.controller

const modeLabel = { installed: '安装版', portable: '便携版', unavailable: '未启用更新' }
const sizeUnits = ['B', 'KB', 'MB', 'GB']
const sizeFormat = new Intl.NumberFormat('zh-CN', { maximumFractionDigits: 1 })

function formatDownloadSize(bytes: number) {
  let size = bytes
  let unit = 0
  while (size >= 1000 && unit < sizeUnits.length - 1) {
    size /= 1000
    unit += 1
  }
  return `${sizeFormat.format(size)} ${sizeUnits[unit]}`
}

const guidance = computed(() => {
  if (!props.desktop) return '这是网页预览，请在 Windows 桌面版检查更新。'
  if (info.value?.mode === 'portable') return '便携版需手动更新：下载新版 ZIP，解压后运行。'
  if (info.value?.mode === 'unavailable') return '此版本不能在线检查更新，请前往官方下载。'
  return ''
})
const status = computed(() => {
  if (pending.value === 'info') return '正在读取当前版本…'
  if (pending.value === 'check') return '正在检查更新…'
  if (pending.value === 'install') {
    switch (installProgress.value?.phase) {
      case 'downloading':
        return '正在下载更新…'
      case 'verifying':
        return '正在校验更新签名…'
      case 'installing':
        return '正在启动安装程序，应用即将退出…'
      default:
        return '正在准备下载…'
    }
  }
  if (available.value) return `发现新版本 v${available.value.version}`
  return checked.value ? '已是最新版本。' : ''
})
const showDownload = computed(
  () =>
    pending.value === 'install' &&
    (!installProgress.value || installProgress.value.phase === 'downloading'),
)
const downloadSize = computed(() => {
  const progress = installProgress.value
  if (progress?.phase !== 'downloading') return ''
  const downloaded = formatDownloadSize(progress.downloadedBytes)
  if (downloadPercent.value === undefined || progress.totalBytes === null)
    return `已下载 ${downloaded}`
  return `已下载 ${downloaded} / ${formatDownloadSize(progress.totalBytes)}`
})
</script>

<template>
  <section class="toolbox-paper update-settings" aria-labelledby="app-update-heading">
    <header class="update-heading">
      <h2 id="app-update-heading">应用更新</h2>
      <p v-if="info" class="toolbox-muted update-version">
        当前版本 <strong>v{{ info.version }}</strong>
        <span>{{ modeLabel[info.mode] }}</span>
      </p>
    </header>
    <p v-if="guidance" class="toolbox-muted">{{ guidance }}</p>
    <label v-if="canCheck" class="update-preference">
      <input
        type="checkbox"
        :checked="autoCheck"
        :disabled="schedulingAutoCheck"
        @change="setAutoCheck(($event.currentTarget as HTMLInputElement).checked)"
      />
      自动检查更新（启动时及每小时）
    </label>
    <p v-if="preferenceWarning" class="toolbox-warning" role="status">{{ preferenceWarning }}</p>
    <p v-if="status" class="update-status" role="status">{{ status }}</p>
    <div v-if="showDownload" class="update-download">
      <progress
        class="update-progress"
        max="100"
        :value.attr="downloadPercent"
        aria-label="更新下载进度"
        :aria-valuetext="
          downloadPercent === undefined ? undefined : `${downloadPercent}%，${downloadSize}`
        "
      />
      <p v-if="downloadSize" class="update-download-size">
        <span>{{ downloadSize }}</span>
        <strong v-if="downloadPercent !== undefined">{{ downloadPercent }}%</strong>
      </p>
    </div>
    <p v-if="error" class="toolbox-warning" role="alert">{{ error }}</p>
    <details v-if="available?.notes" class="update-notes">
      <summary>查看更新说明</summary>
      <p>{{ available.notes }}</p>
    </details>
    <p v-if="canInstall" class="toolbox-muted">安装时会退出应用，请先保存截图和录屏。</p>
    <div v-if="desktop" class="update-actions">
      <button
        v-if="canInstall"
        type="button"
        class="toolbox-button is-primary"
        :disabled="Boolean(pending)"
        @click="install"
      >
        下载并安装
      </button>
      <button
        v-if="canCheck || !info"
        type="button"
        class="toolbox-button"
        :disabled="Boolean(pending)"
        @click="checkNow"
      >
        检查更新
      </button>
      <button
        type="button"
        class="toolbox-button"
        :disabled="Boolean(pending)"
        @click="openDownloads"
      >
        官方下载
      </button>
    </div>
    <div v-else>
      <a
        class="toolbox-button update-link"
        href="https://github.com/bubblesplant/pc-timer/releases/latest"
        target="_blank"
        rel="noopener noreferrer"
      >
        官方下载
      </a>
    </div>
  </section>
</template>

<style scoped>
.update-settings {
  display: grid;
  max-width: 800px;
  gap: 8px;
  margin-bottom: 15px;
}

.update-heading,
.update-actions,
.update-version,
.update-preference {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 9px;
  align-items: center;
}

.update-heading {
  justify-content: space-between;
}

.update-version strong {
  color: var(--ink);
  font-family: var(--numbers);
}

.update-version span {
  padding: 1px 5px;
  border-radius: 4px;
  background: var(--bookmark);
  color: var(--ink);
  font-size: 12px;
}

.update-preference {
  width: fit-content;
  min-height: 24px;
  font-size: 13px;
  cursor: pointer;
}

.update-preference input {
  margin: 0;
  accent-color: var(--primary-ink);
}

.update-status,
.update-notes {
  color: var(--primary-ink);
  font-size: 13px;
}

.update-download {
  display: grid;
  max-width: 420px;
  gap: 4px;
}

.update-progress {
  display: block;
  width: 100%;
  height: 8px;
  accent-color: var(--primary-ink);
}

.update-progress:not(:indeterminate) {
  appearance: none;
  overflow: hidden;
  border-radius: 999px;
}

.update-progress::-webkit-progress-bar {
  background: var(--bookmark);
}

.update-progress::-webkit-progress-value {
  border-radius: 999px;
  background: var(--primary-ink);
}

.update-download-size {
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  gap: 2px 10px;
  margin: 0;
  color: var(--muted-ink);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
}

.update-download-size strong {
  color: var(--primary-ink);
}

.update-notes summary {
  width: fit-content;
  cursor: pointer;
}

.update-notes p {
  max-height: 160px;
  margin-top: 4px;
  padding: 6px 8px;
  overflow: auto;
  border: 1px solid var(--paper-edge);
  border-radius: 6px;
  background: var(--paper-bright);
  color: var(--muted-ink);
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.update-link {
  text-decoration: none;
}
</style>
