<script setup vapor lang="ts">
import type { UnlistenFn } from '@tauri-apps/api/event'
import type { TimeZoneOption } from './lib/clock'
import { invoke, isTauri } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { computed, nextTick, onMounted, onUnmounted, ref, useTemplateRef } from 'vue'
import {
  formatClock,
  formatSystemClock,
  getDefaultTimeZone,
  getTimeZoneLabel,
  isValidTimeZone,
  listTimeZones,
} from './lib/clock'

interface SystemTimeZone {
  id: string
  offsetMinutes: number
}

interface TaskbarAppearance {
  dark: boolean
  accent: string | null
}

type Picker = 'home' | 'system'
type CompactMode = 'transparent' | 'cover'

const homeKey = 'pc-timer.home-zone'
const compactKey = 'pc-timer.compact'
const desktop = isTauri()
const initialTimeZone = getDefaultTimeZone()
const savedTimeZone = readPreference(homeKey)
const homeTimeZone = ref(isValidTimeZone(savedTimeZone) ? savedTimeZone : initialTimeZone)
const instant = ref(new Date())
const systemTimeZone = ref<SystemTimeZone | null>(null)
const systemOptions = ref<TimeZoneOption[]>([])
const systemReadFailed = ref(false)
const taskbarReady = ref(false)
const taskbarAppearance = ref<TaskbarAppearance | null>(null)
const compact = ref<CompactMode | null>(null)
const compactBusy = ref(false)
const compactNotice = ref('')
const notice = ref('')
const picker = ref<Picker>('home')
const selectedZone = ref('')
const search = ref('')
const pickerError = ref('')
const pickerOpen = ref(false)
const saving = ref(false)
const loadingOptions = ref(false)
const settings = useTemplateRef<HTMLDialogElement>('settings')
const optionList = useTemplateRef<HTMLDivElement>('option-list')
const transparentButton = useTemplateRef<HTMLButtonElement>('transparent-button')
const coverButton = useTemplateRef<HTMLButtonElement>('cover-button')
const expandButton = useTemplateRef<HTMLButtonElement>('expand-button')

const homeClock = computed(() => formatClock(instant.value, homeTimeZone.value))
const compactDateContext = computed(
  () => `${homeClock.value.date}，${getTimeZoneLabel(homeTimeZone.value)}`,
)
const taskbarAccent = computed(() => {
  const accent = taskbarAppearance.value?.accent
  return typeof accent === 'string' && /^#[\da-f]{6}$/i.test(accent) ? accent : undefined
})
const systemClock = computed(() => {
  if (!desktop) {
    return formatClock(instant.value, initialTimeZone)
  }
  return systemTimeZone.value
    ? formatSystemClock(instant.value, systemTimeZone.value.offsetMinutes)
    : null
})
const systemLabel = computed(() => {
  if (!desktop) {
    return getTimeZoneLabel(initialTimeZone)
  }
  const currentId = systemTimeZone.value?.id
  const option = systemOptions.value.find((zone) => zone.id === currentId)
  return option?.label.replace(/^\(UTC[^)]*\)\s*/i, '') || currentId || 'Windows'
})
const homeOptions = computed(() => listTimeZones(homeTimeZone.value, initialTimeZone))
const isSystemPicker = computed(() => picker.value === 'system')
const visibleOptions = computed(() => {
  const options = isSystemPicker.value ? systemOptions.value : homeOptions.value
  const terms = search.value.trim().toLowerCase().split(/\s+/)
  return options.filter((zone) =>
    terms.every((term) => `${zone.label} ${zone.id}`.toLowerCase().includes(term)),
  )
})
const canSave = computed(
  () =>
    visibleOptions.value.some((zone) => zone.id === selectedZone.value) &&
    (!isSystemPicker.value || selectedZone.value !== systemTimeZone.value?.id),
)

let tickTimer: number | undefined
let systemTimer: number | undefined
let systemRead = 0
let compactRequest = 0
let mounted = false
const taskbarListeners: UnlistenFn[] = []

function readPreference(key: string) {
  try {
    return window.localStorage.getItem(key)
  } catch {
    return null
  }
}

function writePreference(key: string, value: string) {
  try {
    window.localStorage.setItem(key, value)
    return true
  } catch {
    return false
  }
}

function errorMessage(error: unknown, fallback: string) {
  return typeof error === 'string' && error ? error : fallback
}

function tick() {
  const now = new Date()
  if (Math.floor(now.getTime() / 1000) !== Math.floor(instant.value.getTime() / 1000)) {
    instant.value = now
  }
}

async function refreshSystemClock() {
  if (!desktop) {
    return
  }
  const request = ++systemRead
  try {
    const zone = await invoke<SystemTimeZone>('get_system_time_zone')
    if (request === systemRead) {
      systemTimeZone.value = zone
      systemReadFailed.value = false
    }
  } catch {
    if (request === systemRead) {
      systemTimeZone.value = null
      systemReadFailed.value = true
    }
  }
}

async function loadSystemOptions() {
  if (!desktop || loadingOptions.value || systemOptions.value.length) {
    return
  }
  loadingOptions.value = true
  try {
    systemOptions.value = await invoke<TimeZoneOption[]>('list_system_time_zones')
  } catch (error) {
    if (pickerOpen.value && isSystemPicker.value) {
      pickerError.value = errorMessage(
        error,
        '无法读取 Windows 的时区列表。你仍可在 Windows 设置中修改。',
      )
    }
  } finally {
    loadingOptions.value = false
  }
}

async function setCompact(mode: CompactMode | null) {
  if (!taskbarReady.value || compactBusy.value || compact.value === mode) {
    return
  }
  const previousMode = compact.value
  const previousButton = mode ? modeButton(mode) : expandButton.value
  const keepFocus = previousButton !== null && document.activeElement === previousButton
  const request = ++compactRequest
  compactBusy.value = true
  compactNotice.value = ''
  if (mode) {
    taskbarAppearance.value = null
  }
  try {
    const appearance = await invoke<TaskbarAppearance | null>('set_compact_mode', {
      mode,
    })
    if (request !== compactRequest) {
      return
    }
    taskbarAppearance.value = mode ? (taskbarAppearance.value ?? appearance) : null
    compact.value = mode
    notice.value = writePreference(compactKey, mode ?? 'false') ? '' : '无法记住小钟模式。'
    compactNotice.value = mode ? notice.value : ''
    if (!mode) {
      void refreshSystemClock()
    }
  } catch (error) {
    if (request === compactRequest) {
      if (mode) {
        notice.value = errorMessage(error, '无法显示小钟。请确认系统时钟可见后再试。')
      } else {
        compactNotice.value = errorMessage(error, '无法展开设置，请再试一次。')
      }
    }
  } finally {
    if (request === compactRequest) {
      compactBusy.value = false
      if (keepFocus) {
        await focusModeButton(previousMode ?? mode)
      }
    }
  }
}

function modeButton(mode: CompactMode | null) {
  return mode === 'cover' ? coverButton.value : transparentButton.value
}

async function focusModeButton(mode: CompactMode | null) {
  await nextTick()
  const button = compact.value ? expandButton.value : modeButton(mode)
  button?.focus({ preventScroll: true })
}

function onTaskbarUnavailable(payload: string) {
  const previousMode = compact.value
  const keepFocus = expandButton.value !== null && document.activeElement === expandButton.value
  compactRequest++
  compact.value = null
  compactBusy.value = false
  compactNotice.value = ''
  taskbarAppearance.value = null
  notice.value = errorMessage(payload, '找不到 Windows 任务栏上的系统时钟，已返回设置。')
  writePreference(compactKey, 'false')
  void refreshSystemClock()
  if (keepFocus) {
    void focusModeButton(previousMode)
  }
}

async function trackTaskbar<Payload>(event: string, handler: (payload: Payload) => void) {
  const unlisten = await listen<Payload>(event, ({ payload }) => {
    if (mounted) {
      handler(payload)
    }
  })
  if (mounted) {
    taskbarListeners.push(unlisten)
  } else {
    unlisten()
  }
}

function stopTaskbarTracking() {
  for (const unlisten of taskbarListeners.splice(0)) {
    unlisten()
  }
}

async function initializeTaskbar() {
  try {
    await trackTaskbar('taskbar-clock-unavailable', onTaskbarUnavailable)
    if (!mounted) {
      return
    }
    await trackTaskbar<TaskbarAppearance>('taskbar-appearance-changed', (appearance) => {
      if (compact.value || compactBusy.value) {
        taskbarAppearance.value = appearance
      }
    })
    if (!mounted) {
      return
    }
    taskbarReady.value = true
    const savedMode = readPreference(compactKey)
    if (savedMode === 'cover') {
      await setCompact(savedMode)
    } else if (savedMode === 'transparent' || savedMode === 'true') {
      await setCompact('transparent')
    }
  } catch {
    stopTaskbarTracking()
    if (mounted) {
      notice.value = '暂时无法连接任务栏，请重启应用后再试。'
    }
  }
}

function openPicker(target: Picker) {
  if (compactBusy.value) {
    return
  }
  picker.value = target
  selectedZone.value = target === 'home' ? homeTimeZone.value : (systemTimeZone.value?.id ?? '')
  search.value = ''
  pickerError.value = ''
  notice.value = ''
  pickerOpen.value = true
  settings.value?.showModal()
  optionList.value?.scrollTo(0, 0)
  if (target === 'system') {
    void loadSystemOptions()
  }
}

function closePicker() {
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
    homeTimeZone.value = id
    notice.value = writePreference(homeKey, id)
      ? '已保存真实时区。'
      : '真实时区已更新，但无法保存到下次启动。'
    closePicker()
    return
  }

  pickerError.value = ''
  saving.value = true
  try {
    await invoke('set_system_time_zone', { id })
    await refreshSystemClock()
    tick()
    notice.value = '已更新 Windows 时区，真实时区保持不变。'
    settings.value?.close()
  } catch (error) {
    pickerError.value = errorMessage(error, '无法更改 Windows 时区。请在 Windows 设置中重试。')
  } finally {
    saving.value = false
  }
}

async function openWindowsSettings() {
  try {
    await invoke('open_time_zone_settings')
    closePicker()
  } catch (error) {
    pickerError.value = errorMessage(
      error,
      '请从 Windows 的「设置 → 时间和语言 → 日期和时间」打开。',
    )
  }
}

function refreshOnFocus() {
  if (!document.hidden) {
    tick()
    if (!saving.value && !compact.value) {
      void refreshSystemClock()
    }
  }
}

onMounted(() => {
  mounted = true
  if (!isValidTimeZone(savedTimeZone)) {
    writePreference(homeKey, homeTimeZone.value)
  }
  tickTimer = window.setInterval(tick, 200)
  if (desktop) {
    void refreshSystemClock()
    void loadSystemOptions()
    void initializeTaskbar()
    systemTimer = window.setInterval(refreshOnFocus, 3000)
  }
  window.addEventListener('focus', refreshOnFocus)
  document.addEventListener('visibilitychange', refreshOnFocus)
})

onUnmounted(() => {
  mounted = false
  compactRequest++
  stopTaskbarTracking()
  window.clearInterval(tickTimer)
  window.clearInterval(systemTimer)
  window.removeEventListener('focus', refreshOnFocus)
  document.removeEventListener('visibilitychange', refreshOnFocus)
})
</script>

<template>
  <main
    v-if="compact"
    class="miniclock"
    :data-mode="compact"
    :data-theme="taskbarAppearance?.dark === false ? 'light' : 'dark'"
    :style="{ '--tray-accent': taskbarAccent }"
  >
    <button
      ref="expand-button"
      class="miniclock-button"
      type="button"
      aria-label="展开时区设置"
      aria-describedby="mini-time mini-date-context mini-status"
      :title="compactNotice || `真实时间：${homeClock.time}，${compactDateContext}。点击展开设置。`"
      :disabled="compactBusy"
      @click="setCompact(null)"
    >
      <span class="mini-art" aria-hidden="true" />
      <time id="mini-time" class="mini-time" :datetime="instant.toISOString()">
        {{ homeClock.time }}
      </time>
    </button>
    <span id="mini-date-context" class="mini-sr-only">{{ compactDateContext }}</span>
    <span id="mini-status" class="mini-sr-only" aria-live="polite">{{ compactNotice }}</span>
  </main>

  <main v-else class="workspace">
    <header class="masthead">
      <div class="brand">
        <img src="/clock.svg" width="44" height="44" alt="" />
        <div>
          <h1>时区浮标</h1>
          <p>你的时间，不随系统走</p>
        </div>
      </div>
      <div class="clock-actions">
        <button
          ref="cover-button"
          type="button"
          class="collapse-button"
          :disabled="!taskbarReady || compactBusy"
          :title="desktop ? '在原时钟那一格显示大字时间' : '覆盖原时钟仅在桌面版可用'"
          @click="setCompact('cover')"
        >
          <svg viewBox="0 0 24 24" fill="none" aria-hidden="true">
            <path d="M3 5h18v14H3zM3 14h18m-6 2.5h3" />
          </svg>
          覆盖原时钟
        </button>
        <button
          ref="transparent-button"
          type="button"
          class="compact-alternative"
          :disabled="!taskbarReady || compactBusy"
          :title="desktop ? '背景透明，紧贴任务栏，不盖住原时钟' : '透明小钟仅在桌面版可用'"
          @click="setCompact('transparent')"
        >
          透明小钟（不覆盖）
        </button>
      </div>
    </header>

    <section class="home-clock" aria-labelledby="home-heading">
      <div class="home-top">
        <h2 id="home-heading"><span class="live-dot" aria-hidden="true" /> 真实时间</h2>
        <span class="utc-tag">{{ homeClock.offset }}</span>
      </div>
      <time class="home-time" :datetime="instant.toISOString()">
        {{ homeClock.time }}<span class="home-seconds">:{{ homeClock.seconds }}</span>
      </time>
      <p class="home-date">
        {{ homeClock.date }}
      </p>
      <div
        class="second-scale"
        :style="{ '--seconds': `${(Number(homeClock.seconds) / 59) * 100}%` }"
        aria-hidden="true"
      >
        <span />
      </div>
      <div class="home-bottom">
        <div class="home-zone">
          <strong>{{ getTimeZoneLabel(homeTimeZone) }}</strong>
          <span>{{ homeTimeZone }}</span>
        </div>
        <button class="home-edit" type="button" :disabled="compactBusy" @click="openPicker('home')">
          设置真实时区
          <svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="m9 6 6 6-6 6" /></svg>
        </button>
      </div>
    </section>

    <section class="system-clock" aria-labelledby="system-heading">
      <div class="system-top">
        <h2 id="system-heading">
          <svg viewBox="0 0 24 24" fill="none" aria-hidden="true">
            <path d="M3 4h18v13H3zM9 21h6m-3-4v4" />
          </svg>
          系统时间
        </h2>
        <button
          class="system-edit"
          type="button"
          :disabled="!desktop || compactBusy"
          @click="openPicker('system')"
        >
          修改系统时区
        </button>
      </div>
      <div class="system-reading">
        <time v-if="systemClock" class="system-time" :datetime="instant.toISOString()">
          {{ systemClock.time }}<span class="system-seconds">:{{ systemClock.seconds }}</span>
        </time>
        <span v-else class="system-time">--:--</span>
        <div class="system-details">
          <span class="system-zone" :title="systemTimeZone?.id">{{ systemLabel }}</span>
          <span v-if="systemClock" class="system-offset">{{ systemClock.offset }}</span>
        </div>
      </div>
      <p class="system-date">
        {{
          systemClock?.date ??
          (systemReadFailed ? '暂时无法读取 Windows 时区' : '正在读取 Windows 时区…')
        }}
      </p>
    </section>

    <footer class="workspace-note">
      <svg viewBox="0 0 24 24" fill="none" aria-hidden="true">
        <circle cx="12" cy="12" r="9" />
        <path d="M12 11v5m0-8h.01" />
      </svg>
      <p aria-live="polite">
        {{
          notice ||
          (desktop
            ? '首次使用请确认真实时区。修改 Windows 时区不会影响它。'
            : '这是网页预览。修改 Windows 时区或使用任务栏时钟，请打开桌面版。')
        }}
      </p>
    </footer>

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
            @click="closePicker"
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
            @input="optionList?.scrollTo(0, 0)"
          />
        </div>
        <div
          ref="option-list"
          class="zone-list"
          role="radiogroup"
          aria-label="可用时区"
          :aria-busy="isSystemPicker && loadingOptions"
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
                isSystemPicker && loadingOptions ? '正在读取 Windows 时区…' : '没有找到匹配的时区。'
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
            <button class="cancel-button" type="button" :disabled="saving" @click="closePicker">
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
  </main>
</template>
