import type { UpdateController } from './useAppUpdate'
import { computed } from 'vue'

type ShortcutState =
  | 'download'
  | 'downloading'
  | 'verifying'
  | 'restart'
  | 'installing'
  | 'portable'

export function useUpdateShortcut(controller: UpdateController) {
  const { available, canInstall, info, installProgress, installing, pending, ready } = controller
  const state = computed<ShortcutState | null>(() => {
    if (!available.value) return null
    if (info.value?.mode === 'portable') return 'portable'
    if (!canInstall.value) return null
    if (pending.value === 'install') {
      if (installing.value) return 'installing'
      return installProgress.value?.phase === 'verifying' ? 'verifying' : 'downloading'
    }
    return ready.value ? 'restart' : 'download'
  })

  async function activate() {
    if (pending.value) return
    if (state.value === 'download') await controller.download()
    else if (state.value === 'restart') await controller.install()
    else if (state.value === 'portable') await controller.openDownloads()
  }

  return { state, activate }
}
