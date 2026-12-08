import { onScopeDispose, ref } from 'vue'

const sampleIntervalMs = 500

export function useDownloadSpeed() {
  const bytesPerSecond = ref<number | null>(null)
  let timer: ReturnType<typeof setInterval> | undefined
  let downloadedBytes = 0
  let sampleBytes = 0
  let sampledAt = 0
  let disposed = false

  function reset() {
    clearInterval(timer)
    timer = undefined
    bytesPerSecond.value = null
  }

  function record(bytes: number) {
    if (disposed) return
    downloadedBytes = bytes
    if (timer !== undefined) return

    sampleBytes = bytes
    sampledAt = performance.now()
    timer = setInterval(() => {
      const now = performance.now()
      const elapsed = now - sampledAt
      if (elapsed <= 0) return

      bytesPerSecond.value = (Math.max(0, downloadedBytes - sampleBytes) * 1000) / elapsed
      sampleBytes = downloadedBytes
      sampledAt = now
    }, sampleIntervalMs)
  }

  onScopeDispose(() => {
    disposed = true
    reset()
  }, true)

  return { bytesPerSecond, record, reset }
}
