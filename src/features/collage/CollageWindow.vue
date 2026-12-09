<script setup vapor lang="ts">
import type { CollageMode, FreePlacements } from './layout'
import { computed, onMounted, onUnmounted, ref, useTemplateRef, watch } from 'vue'
import ToolboxIcon from '../toolbox/ToolboxIcon.vue'
import CollageAssetList from './CollageAssetList.vue'
import CollagePreview from './CollagePreview.vue'
import CollageSettingsPanel from './CollageSettingsPanel.vue'
import { useCollageWorkspace } from './useCollageWorkspace'
import './collage.css'

const workspace = useCollageWorkspace()
const {
  recovery,
  recoveryWarning,
  desktop,
  initialized,
  loading,
  busy,
  error,
  saveError,
  status,
  failures,
  closePrompt,
  dragFiles,
  visibleAssets,
  selected,
  settings,
  geometry,
  background,
  canEdit,
  canUndo,
  canRedo,
  closeAfterCopy,
  closeAfterSave,
} = workspace

const modes = { vertical: '纵向', horizontal: '横向', free: '自由' } as const
const modePrompt = ref<CollageMode | null>(null)
const dialog = useTemplateRef<HTMLDialogElement>('dialog')
const activePrompt = computed(() =>
  recovery.value ? 'recovery' : closePrompt.value ? 'close' : modePrompt.value ? 'mode' : null,
)
const dialogHeading = computed(() =>
  activePrompt.value === 'recovery'
    ? '恢复拼图草稿'
    : activePrompt.value === 'close'
      ? '关闭拼图工作台'
      : '切换拼图布局',
)

function chooseMode(mode: CollageMode) {
  if (mode === settings.value.mode || !canEdit.value) return
  if (settings.value.mode === 'free' && visibleAssets.value.length) modePrompt.value = mode
  else workspace.switchMode(mode)
}

function confirmMode() {
  const mode = modePrompt.value
  modePrompt.value = null
  if (mode) workspace.switchMode(mode)
}

function cancelPrompt() {
  if (busy.value) return
  if (activePrompt.value === 'close') closePrompt.value = false
  if (activePrompt.value === 'mode') modePrompt.value = null
}

function editPlacement(free: FreePlacements) {
  workspace.setSettings({ ...settings.value, free })
}

function isTextControl(target: EventTarget | null) {
  return (
    target instanceof HTMLElement &&
    Boolean(target.closest('input, textarea, select, [contenteditable="true"]'))
  )
}

function keyDown(event: KeyboardEvent) {
  if (!canEdit.value || activePrompt.value || event.defaultPrevented) return
  const key = event.key.toLowerCase()
  if (event.altKey && key === 'd' && !event.repeat) {
    event.preventDefault()
    workspace.capture()
    return
  }
  if (isTextControl(event.target)) return
  const control = event.ctrlKey || event.metaKey
  if (control && (key === 'z' || key === 'y')) {
    event.preventDefault()
    if (key === 'y' || event.shiftKey) workspace.redo()
    else workspace.undo()
  } else if (key === 'delete') {
    event.preventDefault()
    workspace.removeSelection()
  }
}

function paste(event: ClipboardEvent) {
  if (!canEdit.value || activePrompt.value || isTextControl(event.target)) return
  event.preventDefault()
  workspace.importImages({ kind: 'clipboard' })
}

function focusGap(index: number) {
  document.getElementById(`collage-gap-${index}`)?.focus()
}

watch(
  activePrompt,
  (next) => {
    const modal = dialog.value
    if (!modal) return
    if (next && !modal.open) modal.showModal()
    if (!next && modal.open) modal.close()
  },
  { flush: 'post' },
)

onMounted(() => {
  document.title = '拼图工作台'
  window.addEventListener('keydown', keyDown)
  window.addEventListener('paste', paste)
})

onUnmounted(() => {
  window.removeEventListener('keydown', keyDown)
  window.removeEventListener('paste', paste)
})
</script>

<template>
  <main class="collage-workbench" aria-label="拼图工作台">
    <CollageAssetList
      :assets="visibleAssets"
      :selected="selected"
      :disabled="!canEdit"
      @files="workspace.importImages({ kind: 'files' })"
      @clipboard="workspace.importImages({ kind: 'clipboard' })"
      @capture="workspace.capture"
      @select="workspace.select"
      @reorder="workspace.reorder"
      @remove="workspace.removeSelection"
    />

    <section class="collage-center" aria-label="预览和布局">
      <header class="collage-toolbar">
        <div class="collage-segmented collage-layout-modes" role="group" aria-label="布局模式">
          <button
            v-for="(label, mode) in modes"
            :key="mode"
            type="button"
            :aria-pressed="settings.mode === mode"
            :disabled="!canEdit"
            @click="chooseMode(mode)"
          >
            {{ label }}
          </button>
        </div>
        <div class="collage-history" role="group" aria-label="编辑记录">
          <button
            class="collage-icon-button"
            type="button"
            :disabled="!canEdit || !canUndo"
            title="撤销（Ctrl+Z）"
            aria-label="撤销"
            @click="workspace.undo"
          >
            <ToolboxIcon name="undo" />
          </button>
          <button
            class="collage-icon-button"
            type="button"
            :disabled="!canEdit || !canRedo"
            title="重做（Ctrl+Y）"
            aria-label="重做"
            @click="workspace.redo"
          >
            <ToolboxIcon name="redo" />
          </button>
        </div>
      </header>

      <div
        v-if="
          (error && !activePrompt && initialized) ||
          saveError ||
          (recoveryWarning && !recovery) ||
          failures.length ||
          status
        "
        class="collage-feedback"
      >
        <p v-if="error && !activePrompt && initialized" class="collage-warning" role="alert">
          {{ error }}
        </p>
        <div v-if="saveError && !activePrompt" class="collage-save-error">
          <p class="collage-warning" role="alert">{{ saveError }}</p>
          <button
            class="toolbox-button"
            type="button"
            :disabled="!canEdit"
            @click="workspace.retrySave"
          >
            重试保存草稿
          </button>
        </div>
        <p v-if="recoveryWarning && !recovery" class="collage-warning" role="status">
          {{ recoveryWarning }}
        </p>
        <p v-if="status" class="collage-success" role="status">{{ status }}</p>
        <details v-if="failures.length" class="collage-warning" :open="failures.length < 4">
          <summary>{{ failures.length }} 张图片未加入</summary>
          <ul>
            <li v-for="(failure, index) in failures" :key="`${failure.name}-${index}`">
              {{ failure.name }} · {{ failure.message }}
            </li>
          </ul>
        </details>
      </div>

      <CollagePreview
        :assets="visibleAssets"
        :geometry="geometry"
        :settings="settings"
        :background="background"
        :selected="selected"
        :disabled="!canEdit"
        @select="workspace.select"
        @select-items="workspace.selectItems"
        @edit="editPlacement"
        @edit-gap="focusGap"
      >
        <div class="collage-empty">
          <span class="collage-empty-icon"><ToolboxIcon name="collage" /></span>
          <template v-if="!desktop">
            <strong>请在 Windows 桌面版中使用拼图工作台</strong>
          </template>
          <template v-else-if="!initialized">
            <p v-if="error" class="collage-warning" role="alert">{{ error }}</p>
            <button
              v-if="error"
              class="toolbox-button"
              type="button"
              :disabled="loading"
              @click="workspace.connect"
            >
              重试
            </button>
            <strong v-else role="status">正在打开拼图工作台…</strong>
          </template>
          <template v-else>
            <strong>拖入图片开始拼图</strong>
            <p>也可以打开文件、粘贴图片或新建截图。</p>
          </template>
        </div>
      </CollagePreview>
    </section>

    <CollageSettingsPanel
      :settings="settings"
      :geometry="geometry"
      :assets="visibleAssets"
      :selected="selected"
      :background="background"
      :disabled="!canEdit"
      :busy="busy"
      :close-after-copy="closeAfterCopy"
      :close-after-save="closeAfterSave"
      @edit="workspace.setSettings"
      @output="workspace.output"
      @close-after="workspace.setCloseAfter"
    />

    <div
      v-if="dragFiles && canEdit && !activePrompt"
      class="collage-drop-overlay"
      aria-hidden="true"
    >
      <span><ToolboxIcon name="pin" />松开鼠标加入图片</span>
    </div>

    <dialog
      ref="dialog"
      class="collage-dialog"
      aria-labelledby="collage-dialog-title"
      @cancel.prevent="cancelPrompt"
    >
      <h2 id="collage-dialog-title">{{ dialogHeading }}</h2>
      <template v-if="activePrompt === 'recovery'">
        <p>
          {{
            recovery?.assetIds.length
              ? `上次的草稿包含 ${recovery.assetIds.length} 张图片。`
              : '上次的画布设置已保存在本机。'
          }}
        </p>
        <p v-if="recoveryWarning" class="collage-warning">{{ recoveryWarning }}</p>
        <p v-if="error" class="collage-warning" role="alert">{{ error }}</p>
        <div class="collage-dialog-actions">
          <button
            class="toolbox-button"
            type="button"
            :disabled="Boolean(busy)"
            @click="workspace.resolveRecovery(false)"
          >
            丢弃草稿
          </button>
          <button
            class="toolbox-button collage-emphasis"
            type="button"
            autofocus
            :disabled="Boolean(busy)"
            @click="workspace.resolveRecovery(true)"
          >
            恢复草稿
          </button>
        </div>
      </template>
      <template v-else-if="activePrompt === 'close'">
        <p>草稿包含尚未输出的修改。可以保留草稿，稍后继续编辑。</p>
        <div class="collage-dialog-actions">
          <button class="toolbox-button" type="button" autofocus @click="cancelPrompt">
            继续编辑
          </button>
          <button class="toolbox-button" type="button" @click="workspace.confirmClose(true)">
            丢弃并关闭
          </button>
          <button
            class="toolbox-button collage-emphasis"
            type="button"
            @click="workspace.confirmClose(false)"
          >
            保留并关闭
          </button>
        </div>
      </template>
      <template v-else-if="activePrompt === 'mode'">
        <p>切换布局将重新排列素材，并清空当前模式的撤销记录。</p>
        <div class="collage-dialog-actions">
          <button class="toolbox-button" type="button" autofocus @click="cancelPrompt">取消</button>
          <button class="toolbox-button collage-emphasis" type="button" @click="confirmMode">
            切换为{{ modes[modePrompt!] }}
          </button>
        </div>
      </template>
    </dialog>
  </main>
</template>
