import { ref } from 'vue'
import { toolboxError, toolboxRequest } from './toolboxApi'

interface StartupSnapshot {
  enabled: boolean
}

export type WindowsStartupController = ReturnType<typeof useWindowsStartup>

export function useWindowsStartup(desktop: boolean) {
  const enabled = ref<boolean | null>(null)
  const pending = ref<'read' | 'write' | null>(null)
  const error = ref('')

  async function update(next?: boolean) {
    if (!desktop || pending.value) return
    const reading = next === undefined
    pending.value = reading ? 'read' : 'write'
    error.value = ''
    try {
      const snapshot = reading
        ? await toolboxRequest<StartupSnapshot>('startup_get')
        : await toolboxRequest<StartupSnapshot>('startup_set', { enabled: next })
      enabled.value = snapshot.enabled
    } catch (failure) {
      error.value = toolboxError(
        failure,
        reading ? '无法读取开机自启动状态。' : '无法更改开机自启动，请重试。',
      )
      enabled.value = reading
        ? null
        : await toolboxRequest<StartupSnapshot>('startup_get').then(
            (snapshot) => snapshot.enabled,
            () => null,
          )
    } finally {
      pending.value = null
    }
  }

  function refresh() {
    return update()
  }

  function toggle() {
    if (enabled.value !== null) return update(!enabled.value)
  }

  return { enabled, pending, error, refresh, toggle }
}
