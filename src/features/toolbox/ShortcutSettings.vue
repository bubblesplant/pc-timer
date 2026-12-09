<script setup vapor lang="ts">
import type { UnlistenFn } from '@tauri-apps/api/event'
import type { ShortcutAction, ShortcutSnapshot } from './toolboxApi'
import { nextTick, onMounted, onUnmounted, ref, shallowRef } from 'vue'
import { chordFromKeydown } from './shortcutChord'
import { toolboxError, toolboxListen, toolboxRequest } from './toolboxApi'

interface CapturedChord {
  captureId: string
  chord: string
}

interface ShortcutDraft {
  actionId: ShortcutAction
  original: string | null
  captureId: string | null
  chord: string | null
}

const props = defineProps<{ desktop: boolean; clickerRunning: boolean }>()
const actions = [
  { id: 'captureRegion', label: '区域截图', description: '冻结当前屏幕并开始框选。' },
  { id: 'pinClipboard', label: '剪贴板贴图', description: '把剪贴板中的图片贴到桌面。' },
  { id: 'toggleAutoClicker', label: '连点启停', description: '开始或立即停止鼠标连点。' },
] as const
const plannedSettings = ['剪贴板与保存', '网络代理', '配置迁移']
const recordingEndedMessage = '录入已结束，原绑定未更改。'

const snapshot = shallowRef<ShortcutSnapshot | null>(null)
const draft = shallowRef<ShortcutDraft | null>(null)
const pending = ref<'load' | 'start' | 'save' | 'clear' | null>(null)
const error = ref('')
const notice = ref('')
let mounted = false
let recordingTimer: number | undefined
const earlyChords: { captureId: string | null; chord: string }[] = []
const listeners: UnlistenFn[] = []

function bindingOf(actionId: ShortcutAction) {
  return snapshot.value?.bindings.find((binding) => binding.actionId === actionId)
}

function accept(next: ShortcutSnapshot) {
  const previous = snapshot.value
  if (!mounted || (previous && next.revision < previous.revision)) return
  snapshot.value = next
  const captureId = draft.value?.captureId
  if (
    captureId &&
    pending.value !== 'save' &&
    previous?.recording?.captureId === captureId &&
    next.recording?.captureId !== captureId
  ) {
    resetDraft(recordingEndedMessage)
  }
}

function acceptChord(chord: string, captureId: string | null) {
  const current = draft.value
  if (!mounted || !current || current.chord) return
  if (captureId !== null && current.captureId !== null && current.captureId !== captureId) return
  if (pending.value === 'start') {
    if (!earlyChords.some((candidate) => candidate.captureId === captureId)) {
      earlyChords.push({ captureId, chord })
    }
  } else if (current.captureId && snapshot.value?.recording?.captureId === current.captureId) {
    draft.value = { ...current, chord }
  }
}

async function connect() {
  if (!props.desktop || pending.value) return
  pending.value = 'load'
  error.value = ''
  try {
    if (!listeners.length) {
      const registrations = await Promise.allSettled([
        toolboxListen<ShortcutSnapshot>('toolbox-shortcuts-changed', accept),
        toolboxListen<CapturedChord>('toolbox-shortcut-captured', ({ captureId, chord }) =>
          acceptChord(chord, captureId),
        ),
      ])
      for (const registration of registrations) {
        if (registration.status === 'fulfilled') {
          if (mounted) listeners.push(registration.value)
          else registration.value()
        }
      }
      if (listeners.length !== 2) {
        for (const detach of listeners.splice(0)) detach()
        if (mounted) throw new Error('无法监听快捷键状态，请重试。')
        return
      }
    }
    accept(await toolboxRequest<ShortcutSnapshot>('shortcuts_get'))
  } catch (failure) {
    if (mounted) error.value = toolboxError(failure, '无法读取快捷键，请重试。')
  } finally {
    if (mounted) pending.value = null
  }
}

async function endRecording(captureId: string | null) {
  window.clearTimeout(recordingTimer)
  if (captureId) await toolboxRequest('shortcut_capture_end', { captureId })
}

function resetDraft(message: string) {
  window.clearTimeout(recordingTimer)
  draft.value = null
  earlyChords.length = 0
  notice.value = message
}

async function cancel(message = '已取消，原绑定未更改。') {
  const current = draft.value
  if (!current || pending.value === 'save') return
  resetDraft(message)
  try {
    await endRecording(current.captureId)
  } catch (failure) {
    if (mounted) error.value = toolboxError(failure, '未能结束录入，请等待系统释放录键。')
  }
}

async function start(actionId: ShortcutAction) {
  if (!mounted || !snapshot.value || pending.value || props.clickerRunning) return
  const previousCaptureId = draft.value?.captureId
  const initial = {
    actionId,
    original: bindingOf(actionId)?.chord ?? null,
    captureId: null,
    chord: null,
  }
  draft.value = initial
  pending.value = 'start'
  error.value = ''
  notice.value = ''
  let recordingId: string | null = null
  try {
    if (previousCaptureId) {
      await endRecording(previousCaptureId)
      if (!mounted || draft.value !== initial) return
    }
    const { captureId } = await toolboxRequest<{ captureId: string }>('shortcut_capture_begin', {
      actionId,
    })
    recordingId = captureId
    if (!mounted || draft.value !== initial || document.hidden) {
      if (mounted && draft.value === initial) resetDraft(recordingEndedMessage)
      await endRecording(captureId)
      return
    }
    draft.value = { ...initial, captureId }
    if (snapshot.value?.recording?.captureId !== captureId) {
      accept(await toolboxRequest<ShortcutSnapshot>('shortcuts_get'))
      if (!mounted || draft.value?.captureId !== captureId) return
      if (snapshot.value?.recording?.captureId !== captureId) {
        resetDraft(recordingEndedMessage)
        return
      }
    }
    const firstChord = earlyChords.find(
      (candidate) => candidate.captureId === null || candidate.captureId === captureId,
    )
    if (firstChord) draft.value = { ...initial, captureId, chord: firstChord.chord }
    window.clearTimeout(recordingTimer)
    recordingTimer = window.setTimeout(() => void cancel('录入超时，原绑定未更改。'), 15_000)
  } catch (failure) {
    await endRecording(recordingId).catch(() => undefined)
    if (mounted) {
      resetDraft('')
      error.value = toolboxError(failure, '无法进入快捷键录入。')
    }
  } finally {
    earlyChords.length = 0
    if (mounted) pending.value = null
  }
}

async function save() {
  const current = draft.value
  if (!current?.chord || pending.value || props.clickerRunning) return
  pending.value = 'save'
  error.value = ''
  notice.value = ''
  try {
    await endRecording(current.captureId)
    if (!mounted) return
    draft.value = { ...current, captureId: null }
    accept(await toolboxRequest<ShortcutSnapshot>('shortcuts_get'))
    if (!mounted || !snapshot.value) return
    if ((bindingOf(current.actionId)?.chord ?? null) !== current.original) {
      draft.value = null
      error.value = '这个绑定已在别处更改。请重新录入。'
      return
    }
    accept(
      await toolboxRequest<ShortcutSnapshot>('shortcut_set', {
        actionId: current.actionId,
        chord: current.chord,
        expectedRevision: snapshot.value.revision,
      }),
    )
    if (mounted) {
      draft.value = null
      notice.value = `已保存快捷键 ${current.chord}。`
    }
  } catch (failure) {
    if (mounted) error.value = toolboxError(failure, '快捷键未保存，原绑定保持不变。')
  } finally {
    if (mounted) pending.value = null
  }
}

async function clearBinding(actionId: 'captureRegion' | 'pinClipboard', label: string) {
  const current = snapshot.value
  if (
    !current ||
    !bindingOf(actionId)?.chord ||
    draft.value ||
    pending.value ||
    props.clickerRunning
  )
    return
  pending.value = 'clear'
  error.value = ''
  notice.value = ''
  try {
    accept(
      await toolboxRequest<ShortcutSnapshot>('shortcut_set', {
        actionId,
        chord: null,
        expectedRevision: current.revision,
      }),
    )
    if (mounted) notice.value = `已解除${label}快捷键。`
  } catch (failure) {
    if (mounted) error.value = toolboxError(failure, '未能解除绑定，原快捷键保持不变。')
  } finally {
    if (mounted) pending.value = null
  }
  if (mounted && !bindingOf(actionId)?.chord) {
    await nextTick()
    document.getElementById(`shortcut-${actionId}`)?.focus({ preventScroll: true })
  }
}

function handleVisibility() {
  if (document.hidden && (draft.value?.captureId || pending.value === 'start')) {
    void cancel(recordingEndedMessage)
  }
}

function handleKey(event: KeyboardEvent) {
  const current = draft.value
  if (!current) return
  if (event.key === 'Escape') {
    event.preventDefault()
    void cancel()
    return
  }
  if (!event.isTrusted || document.hidden || !document.hasFocus()) return
  if (pending.value !== 'start' && !current.captureId) return

  const chord = chordFromKeydown(event)
  if (!chord) return
  event.preventDefault()
  acceptChord(chord, null)
}

onMounted(() => {
  mounted = true
  if (!props.desktop) return
  void connect()
  window.addEventListener('keydown', handleKey)
  document.addEventListener('visibilitychange', handleVisibility)
})

onUnmounted(() => {
  mounted = false
  window.removeEventListener('keydown', handleKey)
  document.removeEventListener('visibilitychange', handleVisibility)
  for (const detach of listeners.splice(0)) detach()
  void endRecording(draft.value?.captureId ?? null).catch(() => undefined)
})

async function saveButton(event: MouseEvent) {
  const button = event.currentTarget as HTMLButtonElement
  await save()
  if (mounted && !draft.value) {
    await nextTick()
    document.getElementById(button.dataset.returnFocus ?? '')?.focus({ preventScroll: true })
  }
}
</script>

<template>
  <section class="toolbox-paper shortcut-settings" aria-labelledby="shortcut-heading">
    <h2 id="shortcut-heading">快捷键</h2>
    <p class="toolbox-muted">
      先点对应行的「录入」，按键后点「保存绑定」。单按 F8
      只是录入示例，不是默认绑定。数字请用主键区上排。
    </p>
    <p v-if="desktop" class="toolbox-muted">
      保存后请保持应用运行。点窗口 × 会收进通知区，快捷键仍可用。
    </p>
    <p v-if="!desktop" class="toolbox-muted">网页预览不能监听或保存系统快捷键。</p>
    <p v-else-if="clickerRunning" class="toolbox-muted">先停止连点，再录入新的快捷键。</p>
    <p v-else-if="pending === 'load'" class="toolbox-muted" role="status">正在读取绑定…</p>

    <div v-for="action in actions" :key="action.id" class="shortcut-row">
      <div>
        <strong>{{ action.label }}</strong>
        <p class="toolbox-muted">{{ action.description }}</p>
        <p v-if="bindingOf(action.id)?.warning" class="toolbox-warning">
          {{ bindingOf(action.id)?.warning }}
        </p>
      </div>
      <div class="shortcut-controls">
        <kbd>{{ snapshot ? bindingOf(action.id)?.chord || '未绑定' : '—' }}</kbd>
        <span
          v-if="bindingOf(action.id)?.chord"
          :class="bindingOf(action.id)?.registered ? 'toolbox-muted' : 'toolbox-warning'"
        >
          {{ bindingOf(action.id)?.registered ? '已生效' : '未生效' }}
        </span>
        <button
          :id="`shortcut-${action.id}`"
          type="button"
          class="toolbox-button"
          :disabled="!desktop || !snapshot || Boolean(pending) || clickerRunning"
          @click="start(action.id)"
        >
          {{ draft?.actionId === action.id ? '重新录入' : '录入' }}
        </button>
        <button
          v-if="action.id !== 'toggleAutoClicker' && bindingOf(action.id)?.chord"
          type="button"
          class="toolbox-button"
          :aria-label="`解除${action.label}绑定`"
          :disabled="!desktop || Boolean(draft) || Boolean(pending) || clickerRunning"
          @click="clearBinding(action.id, action.label)"
        >
          {{ pending === 'clear' ? '正在解除…' : '解除绑定' }}
        </button>
      </div>
      <div v-if="draft?.actionId === action.id" class="shortcut-draft">
        <p aria-live="polite">
          <strong v-if="draft.chord">{{ draft.chord }}</strong>
          <span v-else>{{ pending === 'start' ? '正在开启录入…' : '按下要绑定的快捷键' }}</span>
        </p>
        <button
          type="button"
          class="toolbox-button is-primary"
          :data-return-focus="`shortcut-${action.id}`"
          :disabled="!draft.chord || Boolean(pending) || clickerRunning"
          @click="saveButton"
        >
          {{ pending === 'save' ? '保存中…' : '保存绑定' }}
        </button>
        <button
          type="button"
          class="toolbox-button"
          :disabled="pending === 'save'"
          @click="cancel()"
        >
          取消
        </button>
      </div>
    </div>

    <p v-if="error" class="toolbox-warning" role="alert">{{ error }}</p>
    <p v-if="notice" class="toolbox-muted" role="status">{{ notice }}</p>
    <button
      v-if="desktop && !snapshot && error"
      type="button"
      class="toolbox-button"
      :disabled="Boolean(pending)"
      @click="connect"
    >
      重试
    </button>
  </section>

  <section class="toolbox-paper shortcut-settings planned-settings" aria-label="后续设置">
    <h2>其他设置</h2>
    <ul>
      <li v-for="section in plannedSettings" :key="section">
        <span>{{ section }}</span><small>计划中</small>
      </li>
    </ul>
  </section>
</template>

<style scoped>
.shortcut-settings {
  display: grid;
  max-width: 800px;
  gap: 10px;
}

.shortcut-row {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  gap: 8px;
  align-items: center;
  padding-block: 12px;
  border-top: 1px solid var(--paper-edge);
}

.shortcut-controls,
.shortcut-draft {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: center;
}

.shortcut-controls kbd {
  padding: 3px 7px;
  border: 1px solid var(--paper-edge);
  border-radius: 5px;
  font: 600 13px var(--numbers);
}

.shortcut-draft {
  grid-column: 1 / -1;
  padding: 9px;
  border: 1px solid var(--active-edge);
  border-radius: 8px;
  background: var(--hover-surface);
}

.shortcut-draft p {
  flex: 1 1 110px;
  font-size: 13px;
}

.planned-settings {
  margin-top: 15px;
}

.planned-settings ul {
  display: grid;
  gap: 9px;
  margin: 0;
  padding: 0;
  list-style: none;
}

.planned-settings li {
  display: flex;
  gap: 8px;
  justify-content: space-between;
  color: var(--muted-ink);
  font-size: 13px;
}

@media (max-width: 564px) {
  .shortcut-row {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
