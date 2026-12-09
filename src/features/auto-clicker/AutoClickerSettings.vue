<script setup vapor lang="ts">
import type { ClickButton } from './autoClickerSettings'
import { computed } from 'vue'
import { buttons, maximumInterval, minimumInterval, parseInterval } from './autoClickerSettings'

defineProps<{ disabled: boolean }>()

const button = defineModel<ClickButton>('button', { required: true })
const interval = defineModel<string>('interval', { required: true })
const invalidInterval = computed(() => parseInterval(interval.value) === null)
</script>

<template>
  <fieldset class="clicker-fields" :disabled="disabled" aria-label="连点设置">
    <div class="clicker-pattern">
      <fieldset class="clicker-mouse">
        <legend>鼠标按键</legend>
        <div class="clicker-choices">
          <label v-for="(label, value) in buttons" :key="value">
            <input v-model="button" type="radio" name="auto-clicker-button" :value="value" />
            <span>{{ label }}</span>
          </label>
        </div>
      </fieldset>
      <label class="clicker-field">
        <span>间隔（毫秒）</span>
        <input
          v-model="interval"
          type="text"
          inputmode="numeric"
          maxlength="5"
          :aria-invalid="invalidInterval"
          :aria-describedby="invalidInterval ? 'auto-clicker-interval-error' : undefined"
        />
      </label>
    </div>
    <p v-if="invalidInterval" id="auto-clicker-interval-error" class="clicker-field-error">
      请输入 {{ minimumInterval }}–{{ maximumInterval }} 毫秒之间的整数。
    </p>
  </fieldset>
</template>

<style scoped>
.clicker-fields,
.clicker-mouse {
  min-width: 0;
  margin: 0;
  padding: 0;
  border: 0;
}

.clicker-fields,
.clicker-field {
  display: grid;
  gap: 6px;
  min-width: 0;
}

.clicker-fields {
  gap: 10px;
}

.clicker-pattern {
  display: grid;
  grid-template-columns: minmax(0, 1.4fr) minmax(0, 1fr);
  gap: 10px;
  align-items: end;
}

.clicker-mouse legend,
.clicker-field > span {
  color: var(--muted);
  font-size: 12px;
  font-weight: 650;
}

.clicker-mouse legend {
  margin-bottom: 6px;
  padding: 0;
}

.clicker-choices {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 2px;
  padding: 2px;
  border: 1px solid var(--line);
  border-radius: 7px;
  background: var(--paper-recessed);
}

.clicker-choices label {
  position: relative;
  min-width: 0;
  cursor: pointer;
}

.clicker-choices input {
  position: absolute;
  width: 1px;
  height: 1px;
  opacity: 0;
}

.clicker-choices span {
  display: grid;
  min-height: 28px;
  padding-inline: 2px;
  place-items: center;
  border-radius: 4px;
  color: var(--muted);
  font-size: 12px;
  white-space: nowrap;
}

.clicker-choices input:checked + span {
  background: var(--paper-bright);
  color: var(--blue);
  font-weight: 700;
  box-shadow: 0 1px 3px var(--soft-shadow);
}

.clicker-choices input:focus-visible + span {
  outline: 2px solid var(--focus-ring);
  outline-offset: -2px;
}

.clicker-fields:disabled .clicker-choices label {
  cursor: default;
  opacity: 0.68;
}

.clicker-field input {
  width: 100%;
  min-width: 0;
  height: 34px;
  padding: 4px 8px;
  border: 1px solid var(--control-edge);
  border-radius: 7px;
  background: var(--paper-bright);
  color: var(--ink);
  font: 14px var(--numbers);
  font-variant-numeric: tabular-nums;
}

.clicker-field input:disabled {
  background: var(--paper-recessed);
  color: var(--muted);
}

.clicker-field input[aria-invalid='true'] {
  border-color: var(--warning-edge);
}

.clicker-field-error {
  color: var(--warning-ink);
  font-size: 12px;
}
</style>
