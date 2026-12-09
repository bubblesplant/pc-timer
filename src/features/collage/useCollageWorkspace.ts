import type { CollageAsset, CollageDraft, CollageSettings, CollageSnapshot } from './draft'
import type { CollageMode } from './layout'
import { isTauri } from '@tauri-apps/api/core'
import { getCurrentWebview } from '@tauri-apps/api/webview'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { computed, onMounted, onUnmounted, ref, shallowRef } from 'vue'
import { readPreference, writePreference } from '../../lib/preferences'
import { toolboxError, toolboxListen, toolboxRequest } from '../toolbox/toolboxApi'
import { appendPlacements, assetSize, backgroundColor, emptyDraft, readDraft } from './draft'
import { gridPlacements } from './freeLayout'
import { calculateLayout } from './layout'

export type OutputAction = 'copyImage' | 'saveImage' | 'annotate'
export type OutputFormat = 'png' | 'jpeg'
type ImportRequest = { kind: 'files'; paths?: string[] } | { kind: 'clipboard' }
type Operation = 'import' | 'capture' | 'restore' | 'close' | OutputAction
interface SelectionModifiers {
  toggle?: boolean
  range?: boolean
}
interface ImportFailure {
  name: string
  message: string
}

const closeAfterCopyKey = 'pc-timer.collage-close-after-copy'
const closeAfterSaveKey = 'pc-timer.collage-close-after-save'

export function useCollageWorkspace() {
  const desktop = isTauri()
  const draft = shallowRef(emptyDraft())
  const recovery = shallowRef<CollageDraft | null>(null)
  const recoveryWarning = ref('')
  const assets = shallowRef(new Map<string, CollageAsset>())
  const previous = shallowRef<CollageDraft[]>([])
  const following = shallowRef<CollageDraft[]>([])
  const selected = ref<string[]>([])
  const initialized = ref(false)
  const loading = ref(false)
  const busy = ref<Operation | null>(null)
  const error = ref('')
  const saveError = ref('')
  const status = ref('')
  const failures = ref<ImportFailure[]>([])
  const closePrompt = ref(false)
  const dragFiles = ref(false)
  const closeAfterCopy = ref(readPreference(closeAfterCopyKey) === 'true')
  const closeAfterSave = ref(readPreference(closeAfterSaveKey) === 'true')
  const visibleAssets = computed(() =>
    draft.value.assetIds.flatMap((id) => {
      const asset = assets.value.get(id)
      return asset ? [asset] : []
    }),
  )
  const sizes = computed(() => visibleAssets.value.map(assetSize))
  const settings = computed(() => draft.value.state)
  const geometry = computed(() => calculateLayout(sizes.value, settings.value))
  const background = computed(() => backgroundColor(settings.value, visibleAssets.value))
  const canEdit = computed(
    () => desktop && initialized.value && !busy.value && !recovery.value && !closePrompt.value,
  )
  const canUndo = computed(() => previous.value.length > 0)
  const canRedo = computed(() => following.value.length > 0)

  let queue: Promise<unknown> = Promise.resolve()
  let saveTimer: ReturnType<typeof setTimeout> | undefined
  let disposed = false
  let saved: CollageDraft | null = null
  let lastOutput: CollageDraft | null = null
  let rangeStart: string | null = null
  let refreshQueued = false
  let connected = false
  let windowClosing = false
  const observed = new Set<string>()
  const unapplied = new Set<string>()
  const unacknowledged = new Set<string>()
  const unlisten = new Map<'change' | 'close' | 'drop', () => void>()

  function enqueue<T>(operation: () => Promise<T>) {
    const next = queue.then(operation)
    queue = next.catch(() => {})
    return next
  }

  function cancelSave() {
    clearTimeout(saveTimer)
    saveTimer = undefined
  }

  async function saveDraft() {
    const current = draft.value
    const acceptedIds = [...unacknowledged]
    if (
      windowClosing ||
      !initialized.value ||
      recovery.value ||
      (!acceptedIds.length && saved === current)
    )
      return
    try {
      await toolboxRequest<void>('collage_save_draft', { draft: current, acceptedIds })
      saved = current
      for (const id of acceptedIds) unacknowledged.delete(id)
      saveError.value = ''
    } catch (reason) {
      saveError.value = toolboxError(reason, '无法保存拼图草稿。')
      throw reason
    }
  }

  function scheduleSave() {
    cancelSave()
    saveTimer = setTimeout(() => {
      saveTimer = undefined
      void enqueue(saveDraft).catch(() => {})
    }, 280)
  }

  function replaceDraft(next: CollageDraft) {
    draft.value = next
    selected.value = selected.value.filter((id) => next.assetIds.includes(id))
    if (rangeStart && !next.assetIds.includes(rangeStart)) rangeStart = null
    scheduleSave()
  }

  function commit(next: CollageDraft, newMode = false) {
    if (JSON.stringify(next) === JSON.stringify(draft.value)) return
    previous.value = newMode ? [] : [...previous.value, draft.value]
    following.value = []
    replaceDraft(next)
  }

  function mergePending(initial = false) {
    if (recovery.value || !unapplied.size) return
    const idSet = new Set(draft.value.assetIds)
    const added = [...unapplied].filter((id) => !idSet.has(id))
    for (const id of unapplied) unacknowledged.add(id)
    unapplied.clear()
    if (!added.length) {
      scheduleSave()
      return
    }
    const ids = [...draft.value.assetIds, ...added]
    const state =
      settings.value.mode === 'free'
        ? {
            ...settings.value,
            free: appendPlacements(
              added.map((id) => assetSize(assets.value.get(id)!)),
              settings.value.free,
              settings.value.gap,
            ),
          }
        : settings.value
    const next = { assetIds: ids, state }
    if (initial) replaceDraft(next)
    else commit(next)
  }

  async function refreshSnapshot() {
    const snapshot = await toolboxRequest<CollageSnapshot>('collage_get')
    if (disposed) return
    const updated = new Map(assets.value)
    for (const asset of snapshot.assets) updated.set(asset.id, asset)
    assets.value = updated
    for (const id of snapshot.pendingIds) {
      if (!observed.has(id) && updated.has(id)) {
        observed.add(id)
        unapplied.add(id)
      }
    }
    const first = !initialized.value
    if (first) {
      const stored = snapshot.draft ? readDraft(snapshot.draft, updated) : null
      if (stored) recovery.value = stored
      recoveryWarning.value = snapshot.recoveryWarning ?? ''
      saved = draft.value
      initialized.value = true
    }
    mergePending(first)
  }

  function refresh() {
    if (!connected || refreshQueued || disposed || windowClosing) return
    refreshQueued = true
    void enqueue(async () => {
      refreshQueued = false
      if (!windowClosing) await refreshSnapshot()
    }).catch((reason) => {
      error.value = toolboxError(reason, '无法读取拼图工作台。')
    })
  }

  function run(operation: Operation, message: string, task: () => Promise<void>) {
    if (!desktop || busy.value || disposed || windowClosing) return
    busy.value = operation
    error.value = ''
    status.value = ''
    cancelSave()
    void enqueue(task)
      .catch((reason) => {
        error.value = toolboxError(reason, message)
      })
      .finally(() => {
        busy.value = null
        if (
          !windowClosing &&
          !disposed &&
          !recovery.value &&
          !saveError.value &&
          initialized.value &&
          (saved !== draft.value || unacknowledged.size)
        )
          scheduleSave()
      })
  }

  function resolveRecovery(keep: boolean) {
    const stored = recovery.value
    if (!stored) return
    run('restore', '无法恢复拼图草稿。', async () => {
      if (!keep) {
        await toolboxRequest<void>('collage_discard_draft', { keepPending: true })
        recoveryWarning.value = ''
      }
      recovery.value = null
      previous.value = []
      following.value = []
      draft.value = keep ? stored : emptyDraft()
      saved = keep ? null : draft.value
      await refreshSnapshot()
      await saveDraft()
      status.value = keep ? '已恢复拼图草稿。' : ''
    })
  }

  function importImages(request: ImportRequest) {
    if (!canEdit.value) return
    run('import', '无法添加图片。', async () => {
      failures.value = []
      const result = await toolboxRequest<{ added: number; failed: ImportFailure[] }>(
        'collage_import',
        request,
      )
      failures.value = result.failed
      if (result.added) {
        await refreshSnapshot()
        await saveDraft()
        status.value = `已添加 ${result.added} 张图片。`
      }
    })
  }

  function capture() {
    if (!canEdit.value) return
    run('capture', '无法打开截图工具。', async () => {
      await toolboxRequest('capture_begin', {
        target: { kind: 'region' },
        delayMs: 0,
        includeCursor: false,
        purpose: 'collage',
      })
    })
  }

  function setSettings(state: CollageSettings) {
    if (canEdit.value) commit({ ...draft.value, state })
  }

  function select(id: string, modifiers: SelectionModifiers = {}) {
    const ids = draft.value.assetIds
    if (modifiers.range && rangeStart && ids.includes(rangeStart)) {
      const from = ids.indexOf(rangeStart)
      const to = ids.indexOf(id)
      selected.value = ids.slice(Math.min(from, to), Math.max(from, to) + 1)
    } else if (modifiers.toggle) {
      selected.value = selected.value.includes(id)
        ? selected.value.filter((item) => item !== id)
        : [...selected.value, id]
      rangeStart = id
    } else {
      selected.value = [id]
      rangeStart = id
    }
  }

  function selectItems(ids: string[]) {
    selected.value = ids
    rangeStart = ids[0] ?? null
  }

  function removeSelection() {
    if (!canEdit.value || !selected.value.length) return
    const remaining = draft.value.assetIds.filter((id) => !selected.value.includes(id))
    const free = Object.fromEntries(
      Object.entries(settings.value.free).filter(([id]) => remaining.includes(id)),
    )
    commit({ assetIds: remaining, state: { ...settings.value, free } })
  }

  function reorder(ids: string[]) {
    if (canEdit.value) commit({ ...draft.value, assetIds: ids })
  }

  function switchMode(mode: CollageMode) {
    if (!canEdit.value || mode === settings.value.mode) return
    const free = mode === 'free' ? gridPlacements(sizes.value, {}, settings.value.gap) : {}
    commit({ ...draft.value, state: { ...settings.value, mode, free } }, true)
  }

  function undo() {
    if (!canEdit.value || !previous.value.length) return
    const target = previous.value[previous.value.length - 1]
    following.value = [draft.value, ...following.value]
    previous.value = previous.value.slice(0, -1)
    replaceDraft(target)
  }

  function redo() {
    if (!canEdit.value || !following.value.length) return
    const [target, ...rest] = following.value
    previous.value = [...previous.value, draft.value]
    following.value = rest
    replaceDraft(target)
  }

  function setCloseAfter(action: 'copy' | 'save', enabled: boolean) {
    const [preference, key] =
      action === 'copy' ? [closeAfterCopy, closeAfterCopyKey] : [closeAfterSave, closeAfterSaveKey]
    preference.value = enabled
    if (!writePreference(key, String(enabled))) error.value = '无法保存输出后的关窗设置。'
  }

  async function closeWindow(discard: boolean) {
    if (!discard) await saveDraft()
    cancelSave()
    windowClosing = true
    try {
      await toolboxRequest<void>('collage_close', { discardDraft: discard })
    } catch (reason) {
      windowClosing = false
      throw reason
    }
  }

  function requestClose() {
    if (busy.value || closePrompt.value || windowClosing) return
    if (recovery.value || !initialized.value) {
      run('close', '无法关闭拼图工作台。', () => closeWindow(false))
      return
    }
    const baseline = lastOutput ?? emptyDraft()
    const changes = JSON.stringify(draft.value) !== JSON.stringify(baseline)
    if (changes) closePrompt.value = true
    else run('close', '无法关闭拼图工作台。', () => closeWindow(true))
  }

  function confirmClose(discard: boolean) {
    closePrompt.value = false
    run('close', '无法关闭拼图工作台。', () => closeWindow(discard))
  }

  function retrySave() {
    if (canEdit.value) run('restore', '无法保存拼图草稿。', saveDraft)
  }

  function output(action: OutputAction, format: OutputFormat = 'png') {
    const exported = draft.value
    const { width, height, layers, issue } = geometry.value
    const fill = background.value
    if (!canEdit.value || issue || !layers.length) return
    run(action, '无法输出拼图。', async () => {
      if (draft.value === exported) await saveDraft().catch(() => {})
      const result = await toolboxRequest<{ status: 'done' | 'cancelled' }>('collage_output', {
        action,
        format: fill ? format : 'png',
        width,
        height,
        background: fill,
        layers: layers.map(({ id, rect }) => ({ id, ...rect })),
      })
      if (result.status !== 'done') return
      lastOutput = exported
      status.value =
        action === 'copyImage' ? '已复制整张拼图。' : action === 'saveImage' ? '已保存拼图。' : ''
      if (action === 'annotate') {
        windowClosing = true
        return
      }
      if (
        (action === 'copyImage' && closeAfterCopy.value) ||
        (action === 'saveImage' && closeAfterSave.value)
      ) {
        await refreshSnapshot()
        if (draft.value === lastOutput) await closeWindow(true)
      }
    })
  }

  async function subscribe(
    name: 'change' | 'close' | 'drop',
    subscribeTo: () => Promise<() => void>,
  ) {
    if (unlisten.has(name) || disposed) return
    const stop = await subscribeTo()
    if (disposed) stop()
    else unlisten.set(name, stop)
  }

  async function connect() {
    if (!desktop || loading.value || disposed || windowClosing) return
    loading.value = true
    error.value = ''
    try {
      await subscribe('change', () => toolboxListen('toolbox-collage-changed', refresh))
      await subscribe('close', () =>
        getCurrentWindow().onCloseRequested((event) => {
          event.preventDefault()
          requestClose()
        }),
      )
      await subscribe('drop', () =>
        getCurrentWebview().onDragDropEvent(({ payload }) => {
          dragFiles.value = payload.type === 'enter' || payload.type === 'over'
          if (payload.type === 'drop') importImages({ kind: 'files', paths: payload.paths })
        }),
      )
      if (disposed || windowClosing) return
      connected = true
      await enqueue(refreshSnapshot)
    } catch (reason) {
      if (!disposed) error.value = toolboxError(reason, '无法打开拼图工作台。')
    } finally {
      loading.value = false
    }
  }

  onMounted(connect)

  onUnmounted(() => {
    disposed = true
    cancelSave()
    for (const stop of unlisten.values()) stop()
  })

  return {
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
    connect,
    resolveRecovery,
    importImages,
    capture,
    setSettings,
    select,
    selectItems,
    removeSelection,
    reorder,
    switchMode,
    undo,
    redo,
    setCloseAfter,
    confirmClose,
    retrySave,
    output,
  }
}
