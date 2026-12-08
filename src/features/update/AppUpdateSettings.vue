<script setup vapor lang="ts">
import type { UpdateController } from './useAppUpdate'
import { computed } from 'vue'

const props = defineProps<{ desktop: boolean; controller: UpdateController }>()
const {
  info,
  available,
  autoCheck,
  autoDownload,
  schedulingAutoCheck,
  checked,
  pending,
  ready,
  installing,
  installProgress,
  error,
  preferenceWarning,
  canCheck,
  canAutoDownload,
  setAutoCheck,
  setAutoDownload,
  checkNow,
  openDownloads,
} = props.controller

const modeLabel = { installed: '安装版', portable: '便携版', unavailable: '未启用更新' }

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
    if (installing.value) return '正在安装更新…'
    return installProgress.value?.phase === 'verifying' ? '正在校验更新…' : '正在下载更新…'
  }
  if (ready.value) return '更新已下载，等待重启。'
  if (available.value) return `发现新版本 v${available.value.version}`
  return checked.value ? '已是最新版本。' : ''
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
    <div v-if="canAutoDownload" class="update-auto-download">
      <label class="update-preference">
        <input
          type="checkbox"
          :checked="autoDownload"
          aria-describedby="update-auto-download-help"
          @change="setAutoDownload(($event.currentTarget as HTMLInputElement).checked)"
        />
        自动下载更新
      </label>
      <p id="update-auto-download-help" class="toolbox-muted update-preference-help">
        不勾选时可在右上角手动下载。无论哪种方式，都要点击「重启更新」才会安装。
      </p>
    </div>
    <p v-if="preferenceWarning" class="toolbox-warning" role="status">{{ preferenceWarning }}</p>
    <p v-if="status" class="update-status" role="status">{{ status }}</p>
    <p v-if="error" class="toolbox-warning" role="alert">{{ error }}</p>
    <details v-if="available" class="update-notes">
      <summary>v{{ available.version }} 更新说明</summary>
      <p>{{ available.notes?.trim() || '此版本没有附带更新说明。' }}</p>
    </details>
    <div v-if="desktop" class="update-actions">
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

.update-preference-help {
  margin-inline-start: 22px;
  font-size: 12px;
}

.update-status {
  color: var(--primary-ink);
  font-size: 13px;
}

.update-notes {
  color: var(--muted-ink);
  font-size: 13px;
}

.update-notes summary {
  width: fit-content;
  color: var(--primary-ink);
  cursor: pointer;
}

.update-notes p {
  max-height: 180px;
  margin-block: 5px 3px;
  padding-inline-start: 13px;
  overflow: auto;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.update-link {
  text-decoration: none;
}
</style>
