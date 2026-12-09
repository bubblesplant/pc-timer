<script setup vapor lang="ts">
import type { ClockReading } from '../../lib/clock'

defineProps<{
  reading: ClockReading
  dateTime: string
  zoneId: string
  zoneLabel: string
  disabled: boolean
}>()

const emit = defineEmits<{ edit: [] }>()
</script>

<template>
  <section class="home-clock" aria-labelledby="home-heading">
    <div class="home-top">
      <h2 id="home-heading"><span class="live-dot" aria-hidden="true" /> 真实时间</h2>
      <span class="utc-tag">{{ reading.offset }}</span>
    </div>
    <time class="home-time" :datetime="dateTime">
      {{ reading.time }}<span class="home-seconds">:{{ reading.seconds }}</span>
    </time>
    <p class="home-date">
      {{ reading.date }}
    </p>
    <div
      class="second-scale"
      :style="{ '--seconds': `${(Number(reading.seconds) / 59) * 100}%` }"
      aria-hidden="true"
    >
      <span />
    </div>
    <div class="home-bottom">
      <div class="home-zone">
        <strong>{{ zoneLabel }}</strong>
        <span>{{ zoneId }}</span>
      </div>
      <button class="home-edit" type="button" :disabled="disabled" @click="emit('edit')">
        设置真实时区
        <svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m9 6 6 6-6 6" /></svg>
      </button>
    </div>
  </section>
</template>

<style scoped>
.home-clock {
  padding: 23px 24px 20px;
  border-radius: 18px;
  background: var(--clock-surface);
  color: var(--clock-ink);
  box-shadow: 0 7px 18px var(--shadow);
}

.home-top,
.home-bottom {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.home-top h2 {
  display: flex;
  align-items: center;
  gap: 9px;
  font-size: 15px;
  font-weight: 700;
}

.live-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--clock-signal);
}

.utc-tag {
  padding: 4px 9px 3px;
  border: 1px solid var(--clock-border);
  border-radius: 6px;
  color: var(--clock-muted);
  font-family: var(--numbers);
  font-size: 13px;
  font-variant-numeric: tabular-nums;
  letter-spacing: 0.04em;
  white-space: nowrap;
}

.home-time {
  display: flex;
  align-items: baseline;
  margin-top: 22px;
  font-family: var(--numbers);
  font-size: clamp(57px, 15.4vw, 88px);
  font-weight: 650;
  font-variant-numeric: tabular-nums;
  line-height: 1.03;
  letter-spacing: -0.055em;
  white-space: nowrap;
}

.home-seconds {
  margin-left: 0.1em;
  color: var(--clock-muted);
  font-size: 0.51em;
  letter-spacing: -0.015em;
}

.home-date {
  margin-top: 8px;
  color: var(--clock-muted);
  font-size: 14px;
}

.second-scale {
  position: relative;
  height: 12px;
  margin: 20px 0 15px;
  border-bottom: 1px solid var(--clock-border);
  background: linear-gradient(90deg, var(--clock-border) 1px, transparent 1px) left 5px /
    calc(100% / 59) 6px repeat-x;
}

.second-scale span {
  position: absolute;
  bottom: 0;
  left: min(var(--seconds), calc(100% - 2px));
  width: 2px;
  height: 11px;
  background: var(--clock-signal);
}

.home-zone {
  display: grid;
  gap: 1px;
  min-width: 0;
  line-height: 1.4;
  overflow-wrap: anywhere;
}

.home-zone strong {
  font-size: 14px;
  font-weight: 650;
}

.home-zone span {
  font-size: 11px;
  color: var(--clock-muted);
}

.home-edit {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 6px;
  padding: 7px 6px 7px 10px;
  border: 1px solid var(--clock-border);
  border-radius: 8px;
  background: color-mix(in srgb, var(--clock-ink) 6%, transparent);
  color: var(--clock-ink);
  font-size: 13px;
  font-weight: 650;
  white-space: nowrap;
}

.home-edit:focus-visible {
  outline-color: var(--clock-signal);
}

.home-edit:hover {
  background: color-mix(in srgb, var(--clock-ink) 15%, transparent);
}

.home-edit svg {
  width: 14px;
  height: 14px;
}

@media (max-width: 410px) {
  .home-clock {
    padding-inline: 17px;
  }
}
</style>
