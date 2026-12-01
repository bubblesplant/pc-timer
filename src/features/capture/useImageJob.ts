import type { JobSnapshot } from '../toolbox/toolboxApi'
import { onUnmounted, ref, shallowRef } from 'vue'
import { activeJob, toolboxError, toolboxRequest } from '../toolbox/toolboxApi'

function delay() {
  return new Promise<void>((resolve) => window.setTimeout(resolve, 160))
}

export function useImageJob() {
  const snapshot = shallowRef<JobSnapshot<unknown> | null>(null)
  const pending = ref(false)
  const cancelling = ref(false)
  const cancelError = ref('')
  let disposed = false

  async function cancel() {
    if (!pending.value || cancelling.value) return
    cancelling.value = true
    cancelError.value = ''
    const current = snapshot.value
    if (!current || !activeJob(current)) return
    try {
      await toolboxRequest('job_cancel', { jobId: current.jobId })
    } catch (failure) {
      if (!disposed) {
        cancelError.value = toolboxError(failure, '无法取消任务，请稍后重试。')
        cancelling.value = false
      }
    }
  }

  async function run<Result>(start: () => Promise<JobSnapshot<Result>>) {
    if (disposed || pending.value) return null
    pending.value = true
    cancelling.value = false
    cancelError.value = ''
    snapshot.value = null
    try {
      let current = await start()
      if (disposed || cancelling.value) {
        if (activeJob(current)) {
          try {
            await toolboxRequest('job_cancel', { jobId: current.jobId })
          } catch (failure) {
            if (!disposed) cancelError.value = toolboxError(failure, '无法取消任务，请稍后重试。')
          }
        }
        if (disposed) return null
      }
      snapshot.value = current
      while (activeJob(current)) {
        await delay()
        if (disposed) return null
        const next = await toolboxRequest<JobSnapshot<Result>>('job_get', { jobId: current.jobId })
        if (disposed) return null
        if (next.jobId === current.jobId && next.revision >= current.revision) {
          current = next
          snapshot.value = current
        }
      }
      return disposed ? null : current
    } finally {
      if (!disposed) {
        pending.value = false
        cancelling.value = false
      }
    }
  }

  onUnmounted(() => {
    disposed = true
    void cancel()
  })

  return { snapshot, pending, cancelling, cancelError, run, cancel }
}
