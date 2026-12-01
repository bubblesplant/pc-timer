import { ref } from 'vue'

export const annotationSizeSteps = {
  strokeWidth: [1, 2, 4, 6, 8, 12, 16, 24, 32, 48, 64],
  fontSize: [8, 12, 16, 20, 24, 32, 40, 48, 64, 96, 128],
  brushWidth: [1, 8, 16, 24, 36, 48, 64, 96, 128],
  blockSize: [2, 4, 8, 13, 20, 32, 48, 64, 96, 128],
}

type SizeSetting = keyof typeof annotationSizeSteps

const wheelStep = 24
const wheelIdleMs = 250

export function useWheelSteps() {
  let amount = 0
  let previousTarget: string | undefined
  let previousDirection = 0
  let previousTime = 0

  return (event: WheelEvent, target: string, allowShift = false) => {
    const { ctrlKey, shiftKey, deltaMode, deltaX, deltaY, timeStamp } = event
    const shifted = shiftKey && allowShift
    const delta = shifted ? deltaY || deltaX : deltaY
    if (
      ctrlKey ||
      (shiftKey && !allowShift) ||
      !delta ||
      (!shifted && Math.abs(deltaY) <= Math.abs(deltaX))
    )
      return 0

    event.preventDefault()
    const direction = -Math.sign(delta)
    if (
      target !== previousTarget ||
      direction !== previousDirection ||
      timeStamp - previousTime > wheelIdleMs
    ) {
      amount = wheelStep
    }
    previousTarget = target
    previousDirection = direction
    previousTime = timeStamp
    amount +=
      deltaMode === WheelEvent.DOM_DELTA_PIXEL ? Math.min(Math.abs(delta), wheelStep) : wheelStep
    if (amount < wheelStep) return 0
    amount %= wheelStep
    return direction
  }
}

export function useAnnotationSizing() {
  const sizes = {
    strokeWidth: ref(4),
    fontSize: ref(24),
    brushWidth: ref(36),
    blockSize: ref(13),
  }
  const readWheel = useWheelSteps()

  function resizeWithWheel(event: WheelEvent, setting: SizeSetting, allowShift = false) {
    const direction = readWheel(event, setting, allowShift)
    if (!direction) return

    const size = sizes[setting]
    const steps = annotationSizeSteps[setting]
    const next =
      direction > 0
        ? steps.find((value) => value > size.value)
        : [...steps].reverse().find((value) => value < size.value)
    if (next !== undefined) size.value = next
  }

  return { ...sizes, resizeWithWheel, readWheel }
}
