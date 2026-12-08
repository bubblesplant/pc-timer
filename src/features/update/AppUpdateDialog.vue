<script setup vapor lang="ts">
import type { UpdateController } from './useAppUpdate'
import { useTemplateRef } from 'vue'
import UpdateDownloadProgress from './UpdateDownloadProgress.vue'

const props = defineProps<{ controller: UpdateController }>()
const {
  info,
  available,
  pending,
  ready,
  installing,
  canInstall,
  installProgress,
  downloadPercent,
  downloadBytesPerSecond,
  error,
  download,
  install,
  openDownloads,
} = props.controller

const dialog = useTemplateRef<HTMLDialogElement>('dialog')

function open() {
  const element = dialog.value
  if (element && !element.open) element.showModal()
}

function close() {
  dialog.value?.close()
}

defineExpose({ open })
</script>

<template>
  <dialog ref="dialog" class="update-dialog" aria-labelledby="update-dialog-title">
    <header class="update-dialog-heading">
      <h2 id="update-dialog-title">
        {{ available ? `更新到 v${available.version}` : '应用更新' }}
      </h2>
      <p v-if="info" class="toolbox-muted">当前版本 v{{ info.version }}</p>
    </header>

    <div v-if="pending === 'install' || ready" class="update-dialog-transfer">
      <UpdateDownloadProgress
        :progress="installProgress ?? (installing ? { phase: 'installing' } : null)"
        :percent="downloadPercent"
        :bytes-per-second="downloadBytesPerSecond"
        :ready="ready && pending !== 'install'"
      />
    </div>

    <section class="update-dialog-notes" aria-labelledby="update-dialog-notes-heading" tabindex="0">
      <h3 id="update-dialog-notes-heading">更新说明</h3>
      <p>{{ available?.notes?.trim() || '此版本没有附带更新说明。' }}</p>
    </section>

    <footer class="update-dialog-footer">
      <p v-if="error" class="toolbox-warning" role="alert">{{ error }}</p>
      <p v-else-if="pending !== 'install' && canInstall && !ready" class="toolbox-muted">
        下载不会退出应用。下载完成后，你可以选择何时重启更新。
      </p>
      <div class="update-dialog-actions">
        <button class="toolbox-button" type="button" autofocus @click="close">
          {{ pending === 'install' ? '收起' : '稍后' }}
        </button>
        <template v-if="canInstall && pending !== 'install'">
          <button
            v-if="ready"
            class="toolbox-button is-primary"
            type="button"
            :disabled="Boolean(pending)"
            @click="install"
          >
            重启更新
          </button>
          <button
            v-else
            class="toolbox-button is-primary"
            type="button"
            :disabled="Boolean(pending)"
            @click="download"
          >
            下载更新
          </button>
        </template>
        <button
          v-else-if="info?.mode === 'portable'"
          class="toolbox-button is-primary"
          type="button"
          :disabled="Boolean(pending)"
          @click="openDownloads"
        >
          {{ pending === 'downloads' ? '正在打开…' : '官方下载' }}
        </button>
      </div>
    </footer>
  </dialog>
</template>

<style scoped>
.update-dialog {
  width: min(560px, calc(100% - 24px));
  max-height: calc(100dvh - 24px);
  margin: auto;
  padding: 0;
  overflow: hidden;
  border: 1px solid var(--paper-edge);
  border-radius: 16px;
  background: var(--paper-bright);
  box-shadow: 0 20px 60px #3f304730;
  color: var(--ink);
}

.update-dialog[open] {
  display: flex;
  flex-direction: column;
}

.update-dialog::backdrop {
  background: #3f304762;
}

.update-dialog-heading,
.update-dialog-notes,
.update-dialog-footer {
  padding-inline: clamp(14px, 4vw, 24px);
}

.update-dialog-heading {
  padding-block: 15px 13px;
  border-bottom: 1px solid var(--paper-edge);
}

.update-dialog-heading h2 {
  font-size: 21px;
  font-weight: 750;
  overflow-wrap: anywhere;
}

.update-dialog-transfer {
  margin: 14px clamp(14px, 4vw, 24px) 0;
}

.update-dialog-notes {
  min-height: 0;
  padding-block: 14px 20px;
  overflow: auto;
  overscroll-behavior: contain;
  scrollbar-gutter: stable;
}

.update-dialog-notes:focus-visible {
  outline-offset: -3px;
}

.update-dialog-notes h3 {
  margin: 0 0 6px;
  font-size: 13px;
}

.update-dialog-notes p {
  color: var(--muted-ink);
  font-size: 14px;
  line-height: 1.65;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}

.update-dialog-footer {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 12px;
  align-items: center;
  padding-block: 12px;
  border-top: 1px solid var(--paper-edge);
  background: var(--paper);
}

.update-dialog-footer p {
  flex: 1 1 220px;
}

.update-dialog-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 7px;
  justify-content: flex-end;
  margin-inline-start: auto;
}
</style>
