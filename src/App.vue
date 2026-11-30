<script setup vapor lang="ts">
import { isTauri } from '@tauri-apps/api/core'
import { computed, onMounted, onUnmounted, ref, useTemplateRef } from 'vue'
import HomeClockCard from './features/clocks/HomeClockCard.vue'
import SystemClockCard from './features/clocks/SystemClockCard.vue'
import { useClockTick } from './features/clocks/useClockTick'
import { useHomeTimeZone } from './features/clocks/useHomeTimeZone'
import { useSystemTimeZone } from './features/clocks/useSystemTimeZone'
import TaskbarClock from './features/taskbar/TaskbarClock.vue'
import TaskbarModeButtons from './features/taskbar/TaskbarModeButtons.vue'
import { useTaskbarClock } from './features/taskbar/useTaskbarClock'
import TimeZoneDialog from './features/time-zone/TimeZoneDialog.vue'

const desktop = isTauri()
const notice = ref('')
const timeZoneDialog = useTemplateRef('time-zone-dialog')
const taskbarClock = useTemplateRef('taskbar-clock')
const taskbarControls = useTemplateRef('taskbar-controls')

const { instant, dateTime, tick } = useClockTick()
const { initialTimeZone, homeTimeZone, homeClock, homeLabel, homeOptions, saveHomeTimeZone } =
  useHomeTimeZone(instant)
const {
  systemTimeZone,
  systemOptions,
  systemReadFailed,
  systemClock,
  systemLabel,
  loadingOptions,
  refreshSystemClock,
  loadSystemOptions,
  saveSystemTimeZone,
  openWindowsSettings,
} = useSystemTimeZone(desktop, instant, initialTimeZone)
const {
  compact,
  compactBusy,
  compactNotice,
  taskbarReady,
  taskbarTheme,
  taskbarAccent,
  setCompact,
} = useTaskbarClock({
  desktop,
  onNotice: (message) => {
    notice.value = message
  },
  onExpand: () => {
    void refreshSystemClock()
  },
  isControlFocused: (mode) =>
    (mode ? taskbarControls.value?.isButtonFocused(mode) : taskbarClock.value?.isButtonFocused()) ??
    false,
  focusControl: (mode) => {
    if (mode) {
      taskbarControls.value?.focusButton(mode)
    } else {
      taskbarClock.value?.focusButton()
    }
  },
})

const compactDateContext = computed(() => `${homeClock.value.date}，${homeLabel.value}`)

let systemTimer: number | undefined

function openTimeZoneDialog(target: 'home' | 'system') {
  if (!compactBusy.value) {
    timeZoneDialog.value?.open(target)
  }
}

async function changeSystemTimeZone(id: string) {
  await saveSystemTimeZone(id)
  await refreshSystemClock()
  tick()
}

function refreshOnFocus() {
  if (!document.hidden) {
    tick()
    if (!timeZoneDialog.value?.isSaving() && !compact.value) {
      void refreshSystemClock()
    }
  }
}

onMounted(() => {
  if (desktop) {
    void refreshSystemClock()
    void loadSystemOptions().catch(() => undefined)
    systemTimer = window.setInterval(refreshOnFocus, 3000)
  }
  window.addEventListener('focus', refreshOnFocus)
  document.addEventListener('visibilitychange', refreshOnFocus)
})

onUnmounted(() => {
  window.clearInterval(systemTimer)
  window.removeEventListener('focus', refreshOnFocus)
  document.removeEventListener('visibilitychange', refreshOnFocus)
})
</script>

<template>
  <TaskbarClock
    v-if="compact"
    ref="taskbar-clock"
    :mode="compact"
    :theme="taskbarTheme"
    :accent="taskbarAccent"
    :time="homeClock.time"
    :date-context="compactDateContext"
    :date-time="dateTime"
    :notice="compactNotice"
    :busy="compactBusy"
    @expand="setCompact(null)"
  />

  <main v-else class="workspace">
    <header class="masthead">
      <div class="brand">
        <img src="/clock.svg" width="44" height="44" alt="" />
        <div>
          <h1>时区浮标</h1>
          <p>你的时间，不随系统走</p>
        </div>
      </div>
      <TaskbarModeButtons
        ref="taskbar-controls"
        :desktop="desktop"
        :ready="taskbarReady"
        :busy="compactBusy"
        @select="setCompact"
      />
    </header>

    <HomeClockCard
      :reading="homeClock"
      :date-time="dateTime"
      :zone-id="homeTimeZone"
      :zone-label="homeLabel"
      :disabled="compactBusy"
      @edit="openTimeZoneDialog('home')"
    />
    <SystemClockCard
      :reading="systemClock"
      :date-time="dateTime"
      :zone-id="systemTimeZone?.id"
      :zone-label="systemLabel"
      :read-failed="systemReadFailed"
      :disabled="!desktop || compactBusy"
      @edit="openTimeZoneDialog('system')"
    />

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

    <TimeZoneDialog
      ref="time-zone-dialog"
      :home-zone-id="homeTimeZone"
      :system-zone-id="systemTimeZone?.id"
      :home-options="homeOptions"
      :system-options="systemOptions"
      :loading-system-options="loadingOptions"
      :load-system-options="loadSystemOptions"
      :save-home-time-zone="saveHomeTimeZone"
      :change-system-time-zone="changeSystemTimeZone"
      :open-windows-settings="openWindowsSettings"
      @opened="notice = ''"
      @saved="notice = $event"
    />
  </main>
</template>

<style scoped>
.workspace {
  width: min(100%, 590px);
  margin-inline: auto;
  padding: 28px clamp(16px, 5vw, 32px) 24px;
}

.masthead,
.brand {
  display: flex;
  align-items: center;
  gap: 12px;
}

.masthead {
  justify-content: space-between;
  margin-bottom: 24px;
}

.brand img {
  display: block;
  flex: none;
  box-shadow: 0 3px 8px #1d46bb28;
  border-radius: 11px;
}

.brand h1 {
  font-size: 21px;
  font-weight: 750;
  line-height: 1.3;
}

.brand p {
  margin-top: 3px;
  color: var(--muted);
  font-size: 12px;
}

.workspace-note {
  display: flex;
  align-items: flex-start;
  gap: 8px;
  margin: 17px 2px 0;
  color: var(--muted);
  font-size: 12px;
}

.workspace-note svg {
  width: 16px;
  height: 16px;
  margin-top: 1px;
}

.workspace-note p {
  min-width: 0;
  overflow-wrap: anywhere;
}

@media (max-width: 410px) {
  .workspace {
    padding-top: 20px;
  }
  .masthead {
    margin-bottom: 18px;
  }
}
</style>
