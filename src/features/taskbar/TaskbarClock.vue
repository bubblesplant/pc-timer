<script setup vapor lang="ts">
import type { CompactMode } from './useTaskbarClock'
import { useTemplateRef } from 'vue'

const props = defineProps<{
  mode: CompactMode
  theme: 'light' | 'dark'
  accent?: string
  time: string
  dateContext: string
  dateTime: string
  notice: string
  busy: boolean
}>()

const emit = defineEmits<{
  expand: []
}>()

const expandButton = useTemplateRef<HTMLButtonElement>('expand-button')

function requestExpand(event: MouseEvent) {
  if (!props.busy && (event.type === 'dblclick' || event.detail === 0)) {
    emit('expand')
  }
}

function isButtonFocused() {
  return expandButton.value !== null && document.activeElement === expandButton.value
}

function focusButton() {
  expandButton.value?.focus({ preventScroll: true })
}

defineExpose({ isButtonFocused, focusButton })
</script>

<template>
  <main
    class="miniclock"
    :data-mode="mode"
    :data-theme="theme"
    :style="{ '--tray-accent': accent }"
  >
    <span class="mini-art" aria-hidden="true" />
    <button
      ref="expand-button"
      class="miniclock-button"
      type="button"
      aria-label="展开时区设置"
      aria-describedby="mini-time mini-date-context mini-status"
      :title="notice || `真实时间：${time}，${dateContext}。双击时间展开设置。`"
      :disabled="busy"
      @click="requestExpand"
      @dblclick="requestExpand"
    >
      <time id="mini-time" class="mini-time" :datetime="dateTime">
        {{ time }}
      </time>
    </button>
    <span id="mini-date-context" class="mini-sr-only">{{ dateContext }}</span>
    <span id="mini-status" class="mini-sr-only" aria-live="polite">{{ notice }}</span>
  </main>
</template>

<style scoped>
.miniclock {
  --tray-base: #101010;
  --tray-bg: var(--tray-base);
  --tray-ink: #f6f7f8;
  --tray-hover: #252628;
  --tray-focus: #a7cfff;
  --tray-art-ink: #fff1d2;
  --tray-art-edge: #452b31;
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 2px;
  container: taskbar-clock / size;
  height: 100dvh;
  color-scheme: dark;
  background: var(--tray-bg);
}

.miniclock[data-theme='light'] {
  --tray-base: #e3e4e7;
  --tray-ink: #202326;
  --tray-hover: #d4d6da;
  --tray-focus: #174e9c;
  --tray-art-ink: #4f2333;
  --tray-art-edge: transparent;
  color-scheme: light;
}

.miniclock[data-mode='transparent'] {
  --tray-ink: #fff1d2;
  --tray-art-ink: var(--tray-ink);
  --tray-art-edge: #452b31;
  --tray-focus: #c98598;
}

.miniclock-button {
  position: relative;
  display: inline-flex;
  flex: none;
  padding: 0;
  border: 0;
  color: var(--tray-ink);
  background: var(--tray-bg);
  font-family: 'Segoe UI Variable', 'Segoe UI', sans-serif;
  font-variant-numeric: tabular-nums;
  line-height: 1;
  white-space: nowrap;
}

.miniclock-button:hover:not(:disabled) {
  background: var(--tray-hover);
}

@supports (color: color-mix(in srgb, black, white)) {
  .miniclock {
    --tray-bg: color-mix(in srgb, var(--tray-base) 88%, var(--tray-accent, var(--tray-base)));
  }

  .miniclock-button:hover:not(:disabled) {
    background: color-mix(in srgb, var(--tray-bg) 93%, var(--tray-ink));
  }
}

.miniclock-button:disabled {
  opacity: 1;
}

.miniclock-button:focus-visible {
  outline: 2px solid var(--tray-focus);
  outline-offset: 0;
}

.mini-art {
  display: none;
  flex: none;
  border-inline: 14px solid transparent;
  border-image: url('../../assets/taskbar-window-ledge.png') 0 132 0 137 fill;
  pointer-events: none;
}

.mini-time {
  display: inline-flex;
  flex: none;
  align-items: baseline;
  font-family: var(--numbers);
  font-weight: 700;
}

.miniclock[data-mode='cover'] .mini-time {
  font-size: min(20px, 35cqw, 90cqh);
}

.mini-sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  margin: -1px;
  overflow: hidden;
  clip-path: inset(50%);
  white-space: nowrap;
}

@media (forced-colors: active) {
  .miniclock,
  .miniclock-button,
  .miniclock-button:hover:not(:disabled) {
    color: ButtonText;
    background: ButtonFace;
  }

  .miniclock-button:focus-visible {
    outline-color: Highlight;
  }

  .miniclock[data-mode='transparent'] .mini-time {
    --tray-art-edge: ButtonFace;
  }
}

.miniclock[data-mode='transparent'],
.miniclock[data-mode='transparent'] .miniclock-button,
.miniclock[data-mode='transparent'] .miniclock-button:hover:not(:disabled) {
  background: transparent;
}

.miniclock[data-mode='transparent'] .mini-time {
  font-size: clamp(14px, 18cqw, 20px);
  paint-order: stroke fill;
  -webkit-text-stroke: 2.2px var(--tray-art-edge);
}

@media (forced-colors: none) {
  @container taskbar-clock (min-width: 60px) and (min-height: 22px) {
    .miniclock[data-mode='transparent'] .mini-art {
      position: absolute;
      inset: 0;
      display: block;
      width: min(62px, calc(100% - 2px));
      height: 22px;
      margin: auto;
      border-inline-width: 16px;
    }

    .miniclock[data-mode='transparent'] .miniclock-button {
      color: var(--tray-art-ink);
      transform: translateY(3px);
    }
  }

  @container taskbar-clock (min-width: 104px) and (min-height: 36px) {
    .miniclock[data-mode='transparent'] .mini-art {
      width: calc(100% - 2px);
      height: 38px;
      border-inline-width: 30px;
    }

    .miniclock[data-mode='transparent'] .miniclock-button {
      transform: translateY(5px);
    }
  }

  @container taskbar-clock (min-width: 60px) and (min-height: 38px) {
    .miniclock[data-mode='cover'] .mini-art {
      display: block;
      width: 46px;
      height: 14px;
    }

    .miniclock[data-mode='cover'] .mini-time {
      color: var(--tray-art-ink);
    }
  }
}
</style>
