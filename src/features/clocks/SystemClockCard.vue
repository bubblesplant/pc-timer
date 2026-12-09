<script setup vapor lang="ts">
import type { ClockReading } from '../../lib/clock'

defineProps<{
  reading: ClockReading | null
  dateTime: string
  zoneId?: string
  zoneLabel: string
  readFailed: boolean
  disabled: boolean
}>()

const emit = defineEmits<{ edit: [] }>()
</script>

<template>
  <section class="system-clock" aria-labelledby="system-heading">
    <div class="system-top">
      <h2 id="system-heading">
        <svg viewBox="0 0 24 24" fill="none" aria-hidden="true">
          <path d="M3 4h18v13H3zM9 21h6m-3-4v4" />
        </svg>
        系统时间
      </h2>
      <button class="system-edit" type="button" :disabled="disabled" @click="emit('edit')">
        修改系统时区
      </button>
    </div>
    <div class="system-reading">
      <time v-if="reading" class="system-time" :datetime="dateTime">
        {{ reading.time }}<span class="system-seconds">:{{ reading.seconds }}</span>
      </time>
      <span v-else class="system-time">--:--</span>
      <div class="system-details">
        <span class="system-zone" :title="zoneId">{{ zoneLabel }}</span>
        <span v-if="reading" class="system-offset">{{ reading.offset }}</span>
      </div>
    </div>
    <p class="system-date">
      {{ reading?.date ?? (readFailed ? '暂时无法读取 Windows 时区' : '正在读取 Windows 时区…') }}
    </p>
  </section>
</template>

<style scoped>
.system-clock {
  margin-top: 20px;
  padding: 17px 19px 16px;
  border: 1px solid var(--paper-edge);
  border-radius: 13px;
  background: var(--paper-bright);
}

.system-top,
.system-reading {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.system-top h2 {
  display: flex;
  align-items: center;
  gap: 9px;
  font-size: 15px;
  font-weight: 700;
}

.system-top h2 svg {
  color: var(--primary-ink);
}

.system-edit {
  display: inline-flex;
  flex: none;
  align-items: center;
  gap: 6px;
  padding: 5px 9px;
  border: 1px solid var(--paper-edge);
  border-radius: 8px;
  color: var(--primary-ink);
  background: var(--paper);
  font-size: 12px;
  font-weight: 650;
  white-space: nowrap;
}

.system-edit:hover:not(:disabled) {
  background: var(--hover-surface);
}

.system-reading {
  align-items: flex-end;
  margin-top: 12px;
}

.system-time {
  display: flex;
  align-items: baseline;
  font-family: var(--numbers);
  font-size: clamp(30px, 8vw, 42px);
  font-weight: 650;
  font-variant-numeric: tabular-nums;
  line-height: 1.03;
  letter-spacing: -0.04em;
  white-space: nowrap;
}

.system-seconds {
  margin-left: 0.1em;
  font-size: 0.51em;
  letter-spacing: -0.015em;
}

.system-seconds,
.system-offset,
.system-date {
  color: var(--muted);
}

.system-details {
  display: grid;
  max-width: 57%;
  min-width: 0;
  text-align: right;
}

.system-zone {
  overflow: hidden;
  font-size: 12px;
  font-weight: 650;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.system-offset {
  font-family: var(--numbers);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.system-date {
  margin-top: 5px;
  font-size: 12px;
}

@media (max-width: 410px) {
  .system-clock {
    padding-inline: 14px;
  }
}
</style>
