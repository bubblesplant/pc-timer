import { computed, onMounted, onUnmounted, ref } from 'vue'

export function useClockTick() {
  const instant = ref(new Date())
  const dateTime = computed(() => instant.value.toISOString())
  let timer: number | undefined

  function tick() {
    const now = new Date()
    if (Math.floor(now.getTime() / 1000) !== Math.floor(instant.value.getTime() / 1000)) {
      instant.value = now
    }
  }

  onMounted(() => {
    timer = window.setInterval(tick, 200)
  })

  onUnmounted(() => {
    window.clearInterval(timer)
  })

  return { instant, dateTime, tick }
}
