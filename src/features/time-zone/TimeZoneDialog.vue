<script setup vapor lang="ts">
import type { TimeZoneOption } from '../../lib/clock'
import { computed, ref, useTemplateRef } from 'vue'
import { errorMessage } from '../../lib/command-error'

const props = defineProps<{
  homeZoneId: string
  systemZoneId?: string
  homeOptions: TimeZoneOption[]
  systemOptions: TimeZoneOption[]
  loadingSystemOptions: boolean
  loadSystemOptions: () => Promise<void>
  saveHomeTimeZone: (id: string) => string
  changeSystemTimeZone: (id: string) => Promise<void>
  openWindowsSettings: () => Promise<void>
}>()

const emit = defineEmits<{
  opened: []
  saved: [message: string]
}>()

const picker = ref<'home' | 'system'>('home')
const selectedZone = ref('')
const search = ref('')
const pickerError = ref('')
const pickerOpen = ref(false)
const saving = ref(false)
const settings = useTemplateRef<HTMLDialogElement>('settings')
const optionList = useTemplateRef<HTMLDivElement>('option-list')

const isSystemPicker = computed(() => picker.value === 'system')
const visibleOptions = computed(() => {
  const options = isSystemPicker.value ? props.systemOptions : props.homeOptions
  const terms = search.value.trim().toLowerCase().split(/\s+/)
  return options.filter((zone) =>
    terms.every((term) => `${zone.label} ${zone.id}`.toLowerCase().includes(term)),
  )
})
const canSave = computed(
  () =>
    visibleOptions.value.some((zone) => zone.id === selectedZone.value) &&
    (!isSystemPicker.value || selectedZone.value !== props.systemZoneId),
)

function resetListScroll() {
  optionList.value?.scrollTo(0, 0)
}

function open(target: 'home' | 'system') {
  picker.value = target
  selectedZone.value = target === 'home' ? props.homeZoneId : (props.systemZoneId ?? '')
  search.value = ''
  pickerError.value = ''
  emit('opened')
  pickerOpen.value = true
  settings.value?.showModal()
  resetListScroll()
  if (target === 'system') {
    void loadOptions()
  }
}

async function loadOptions() {
  try {
    await props.loadSystemOptions()
  } catch (error) {
    if (pickerOpen.value && isSystemPicker.value) {
      pickerError.value = errorMessage(
        error,
        '无法读取 Windows 的时区列表。你仍可在 Windows 设置中修改。',
      )
    }
  }
}

function close() {
  if (!saving.value) {
    settings.value?.close()
  }
}

function onCancel(event: Event) {
  if (saving.value) {
    event.preventDefault()
  }
}

async function saveZone() {
  if (!canSave.value || saving.value) {
    return
  }

  const id = selectedZone.value
  if (!isSystemPicker.value) {
    emit('saved', props.saveHomeTimeZone(id))
    close()
    return
  }

  pickerError.value = ''
  saving.value = true
  try {
    await props.changeSystemTimeZone(id)
    emit('saved', '已更新 Windows 时区，真实时区保持不变。')
    settings.value?.close()
  } catch (error) {
    pickerError.value = errorMessage(error, '无法更改 Windows 时区。请在 Windows 设置中重试。')
  } finally {
    saving.value = false
  }
}

async function openWindowsSettings() {
  try {
    await props.openWindowsSettings()
    close()
  } catch (error) {
    pickerError.value = errorMessage(
      error,
      '请从 Windows 的「设置 → 时间和语言 → 日期和时间」打开。',
    )
  }
}

defineExpose({ open, isSaving: () => saving.value })
</script>

<template>
  <dialog
    ref="settings"
    class="zone-dialog"
    aria-labelledby="picker-heading"
    @cancel="onCancel"
    @close="pickerOpen = false"
  >
    <div class="picker">
      <header class="picker-header">
        <div>
          <h2 id="picker-heading">
            {{ isSystemPicker ? '修改系统时区' : '设置真实时区' }}
          </h2>
          <p>
            {{
              isSystemPicker
                ? '应用后，整个 Windows 的时区会改变，真实时区不变。'
                : '请选择你实际所在的时区。保存后，它不随 Windows 的时区变化。'
            }}
          </p>
        </div>
        <button
          class="close-button"
          type="button"
          aria-label="关闭"
          :disabled="saving"
          @click="close"
        >
          <svg viewBox="0 0 24 24" fill="none" aria-hidden="true">
            <path d="m6 6 12 12M6 18 18 6" />
          </svg>
        </button>
      </header>
      <div class="search-field">
        <svg viewBox="0 0 24 24" fill="none" aria-hidden="true">
          <circle cx="10.5" cy="10.5" r="6.5" />
          <path d="m15.5 15.5 4.5 4.5" />
        </svg>
        <input
          v-model="search"
          type="search"
          aria-label="搜索时区"
          placeholder="搜索城市、时区或英文名称"
          autocomplete="off"
          autofocus
          :disabled="saving"
          @input="resetListScroll"
        />
      </div>
      <div
        ref="option-list"
        class="zone-list"
        role="radiogroup"
        aria-label="可用时区"
        :aria-busy="isSystemPicker && loadingSystemOptions"
      >
        <template v-if="pickerOpen">
          <label
            v-for="zone in visibleOptions"
            :key="zone.id"
            class="zone-option"
            :class="{ 'is-selected': selectedZone === zone.id }"
          >
            <input
              v-model="selectedZone"
              type="radio"
              name="time-zone"
              :value="zone.id"
              :disabled="saving"
            />
            <span>
              <strong>{{ zone.label }}</strong>
              <small>{{ zone.id }}</small>
            </span>
          </label>
          <p v-if="!visibleOptions.length" class="zone-empty">
            {{
              isSystemPicker && loadingSystemOptions
                ? '正在读取 Windows 时区…'
                : '没有找到匹配的时区。'
            }}
          </p>
        </template>
      </div>
      <p v-if="pickerError" class="picker-error" role="alert">
        {{ pickerError }}
      </p>
      <footer class="picker-footer">
        <button
          v-if="isSystemPicker"
          class="settings-link"
          type="button"
          :disabled="saving"
          @click="openWindowsSettings"
        >
          打开 Windows 设置
        </button>
        <div class="picker-actions">
          <button class="cancel-button" type="button" :disabled="saving" @click="close">
            取消
          </button>
          <button
            class="primary-button"
            type="button"
            :disabled="saving || !canSave"
            @click="saveZone"
          >
            {{ saving ? '正在应用…' : isSystemPicker ? '应用到 Windows' : '保存真实时区' }}
          </button>
        </div>
      </footer>
    </div>
  </dialog>
</template>

<style scoped src="./time-zone-dialog.css" />
