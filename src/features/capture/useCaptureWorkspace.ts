import type { UnlistenFn } from '@tauri-apps/api/event'
import type { Capabilities, CapturePurpose, CaptureSnapshot, ImageRef } from '../toolbox/toolboxApi'
import { computed, nextTick, onMounted, onUnmounted, ref, shallowRef } from 'vue'
import { activeCapture, toolboxError, toolboxListen, toolboxRequest } from '../toolbox/toolboxApi'

interface CaptureEntry {
  sessionId: string
  image: ImageRef
}

export function useCaptureWorkspace(desktop: boolean) {
  const capabilities = shallowRef<Capabilities | null>(null)
  const entries = shallowRef<CaptureEntry[]>([])
  const selected = ref<string | null>(null)
  const session = shallowRef<CaptureSnapshot | null>(null)
  const starting = ref(false)
  const ready = ref(false)
  const error = ref('')
  const loading = ref(false)
  const image = computed(
    () => entries.value.find((entry) => entry.sessionId === selected.value)?.image ?? null,
  )
  const busy = computed(
    () => starting.value || (session.value !== null && activeCapture(session.value)),
  )
  const canBegin = computed(
    () => ready.value && capabilities.value?.captureModes.includes('region') && !busy.value,
  )

  const completed = new Set<string>()
  let mounted = false
  let detach: UnlistenFn | undefined

  function releaseEvicted(evicted: CaptureEntry[]) {
    for (const { image: removed } of evicted) {
      if (
        image.value?.assetId === removed.assetId ||
        session.value?.image?.assetId === removed.assetId ||
        entries.value.some((entry) => entry.image.assetId === removed.assetId)
      )
        continue
      void toolboxRequest('image_release', { image: removed }).catch(() => undefined)
    }
  }

  function remember(entry: CaptureEntry) {
    const recent = [
      entry,
      ...entries.value.filter(({ sessionId }) => sessionId !== entry.sessionId),
    ]
    entries.value = recent.slice(0, 5)
    selected.value = entry.sessionId
    const evicted = recent.slice(5)
    if (evicted.length) void nextTick(() => releaseEvicted(evicted))
  }

  function openCollageImage(image: ImageRef) {
    remember({ sessionId: `collage-${image.assetId}`, image })
  }

  function accept(snapshot: CaptureSnapshot) {
    if (!mounted || completed.has(snapshot.sessionId)) return
    if (
      session.value?.sessionId === snapshot.sessionId &&
      snapshot.revision <= session.value.revision
    )
      return
    if (
      activeCapture(snapshot) ||
      session.value?.sessionId === snapshot.sessionId ||
      !session.value
    ) {
      session.value = snapshot
    }
    if (activeCapture(snapshot)) {
      error.value = ''
      return
    }
    completed.add(snapshot.sessionId)
    if (completed.size > 32) completed.delete(completed.values().next().value!)
    if (snapshot.state === 'finished' && snapshot.image) {
      remember({ sessionId: snapshot.sessionId, image: snapshot.image })
    } else if (snapshot.state === 'failed') {
      error.value = toolboxError(snapshot.error, '截图失败。请重新框选。')
    }
  }

  async function connect() {
    if (!desktop || !mounted || loading.value) return
    loading.value = true
    error.value = ''
    try {
      if (!detach) {
        const unlisten = await toolboxListen<CaptureSnapshot>('toolbox-capture-changed', accept)
        if (!mounted) {
          unlisten()
          return
        }
        detach = unlisten
      }
      const result = await toolboxRequest<Capabilities>('capabilities')
      if (mounted) {
        capabilities.value = result
        ready.value = true
      }
    } catch (failure) {
      if (mounted) error.value = toolboxError(failure, '无法连接桌面截图，请重试。')
    } finally {
      if (mounted) loading.value = false
    }
  }

  async function begin(purpose: CapturePurpose = 'screenshot') {
    if (!canBegin.value) return
    starting.value = true
    error.value = ''
    try {
      accept(
        await toolboxRequest<CaptureSnapshot>('capture_begin', {
          target: { kind: 'region' },
          delayMs: 0,
          includeCursor: false,
          purpose,
        }),
      )
    } catch (failure) {
      if (mounted)
        error.value = toolboxError(
          failure,
          purpose === 'recording' ? '无法打开录屏选区，请重试。' : '无法开始截图，请重试。',
        )
    } finally {
      if (mounted) starting.value = false
    }
  }

  function update(sessionId: string, next: ImageRef) {
    entries.value = entries.value.map((entry) =>
      entry.sessionId === sessionId ? { ...entry, image: next } : entry,
    )
  }

  onMounted(() => {
    mounted = true
    void connect()
  })

  onUnmounted(() => {
    mounted = false
    detach?.()
  })

  return {
    capabilities,
    entries,
    selected,
    image,
    busy,
    canBegin,
    loading,
    ready,
    error,
    connect,
    begin,
    update,
    openCollageImage,
  }
}
