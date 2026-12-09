<script setup vapor lang="ts">
import type { UnlistenFn } from '@tauri-apps/api/event'
import type { ImageRef, ToolboxPage } from './features/toolbox/toolboxApi'
import { isTauri } from '@tauri-apps/api/core'
import { computed, nextTick, onMounted, onUnmounted, ref, useTemplateRef } from 'vue'
import AutoClickerPanel from './features/auto-clicker/AutoClickerPanel.vue'
import MouseMacroPanel from './features/auto-clicker/MouseMacroPanel.vue'
import { useAutoClicker } from './features/auto-clicker/useAutoClicker'
import { useMouseMacro } from './features/auto-clicker/useMouseMacro'
import CaptureWorkspace from './features/capture/CaptureWorkspace.vue'
import { useCaptureWorkspace } from './features/capture/useCaptureWorkspace'
import HomeClockCard from './features/clocks/HomeClockCard.vue'
import SystemClockCard from './features/clocks/SystemClockCard.vue'
import { useClockTick } from './features/clocks/useClockTick'
import { useHomeTimeZone } from './features/clocks/useHomeTimeZone'
import { useSystemTimeZone } from './features/clocks/useSystemTimeZone'
import PinWorkspace from './features/pin/PinWorkspace.vue'
import TaskbarClock from './features/taskbar/TaskbarClock.vue'
import TaskbarModeButtons from './features/taskbar/TaskbarModeButtons.vue'
import { useTaskbarClock } from './features/taskbar/useTaskbarClock'
import TimeZoneDialog from './features/time-zone/TimeZoneDialog.vue'
import AppearanceSettings from './features/toolbox/AppearanceSettings.vue'
import ShortcutSettings from './features/toolbox/ShortcutSettings.vue'
import { toolboxError, toolboxListen, toolboxRequest } from './features/toolbox/toolboxApi'
import ToolboxSidebar from './features/toolbox/ToolboxSidebar.vue'
import ToolboxTitlebar from './features/toolbox/ToolboxTitlebar.vue'
import { useWindowsStartup } from './features/toolbox/useWindowsStartup'
import TranslationSettings from './features/translate/TranslationSettings.vue'
import TranslationWorkspace from './features/translate/TranslationWorkspace.vue'
import { useTranslation } from './features/translate/useTranslation'
import AppUpdateSettings from './features/update/AppUpdateSettings.vue'
import { useAppUpdate } from './features/update/useAppUpdate'

const desktop = isTauri()
const page = ref<ToolboxPage>('clock')
const notice = ref('')
const imageToolError = ref('')
const timeZoneDialog = useTemplateRef('time-zone-dialog')
const taskbarClock = useTemplateRef('taskbar-clock')
const taskbarControls = useTemplateRef('taskbar-controls')
const clicker = useAutoClicker(desktop)
const { running, stopping, pending: clickerPending, canStop, stop } = clicker
const mouseMacro = useMouseMacro(desktop)
const { active: mouseMacroActive, canStop: canStopMouseMacro, stop: stopMouseMacro } = mouseMacro
const capture = useCaptureWorkspace(desktop)
const translation = useTranslation(desktop)
const updater = useAppUpdate(desktop)
const startup = useWindowsStartup(desktop)

const pageNames: Record<ToolboxPage, string> = {
  clock: '时区时钟',
  clicker: '鼠标连点',
  capture: '截图录屏',
  pin: '贴图与拼图',
  translate: '翻译',
  settings: '设置',
}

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
let mounted = false
const imageToolListeners: UnlistenFn[] = []

function openTimeZoneDialog(target: 'home' | 'system') {
  if (!compactBusy.value) {
    timeZoneDialog.value?.open(target)
  }
}

function translateSelection(text: string) {
  translation.setSourceText(text)
  page.value = 'translate'
}

async function openTranslationSettings() {
  page.value = 'settings'
  await nextTick()
  document.getElementById('translation-settings')?.scrollIntoView({ block: 'start' })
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

async function listenToImageTools() {
  const subscriptions = await Promise.allSettled([
    toolboxListen<ImageRef>('toolbox-collage-edit', async (image) => {
      if (!mounted) return
      try {
        await toolboxRequest('collage_edit_ack', { image })
        if (!mounted) return
        capture.openCollageImage(image)
        page.value = 'capture'
        void setCompact(null)
      } catch (failure) {
        if (mounted) imageToolError.value = toolboxError(failure, '无法打开拼图成图。')
      }
    }),
    ...['toolbox-pin-error', 'toolbox-collage-error'].map((event) =>
      toolboxListen<unknown>(event, (failure) => {
        imageToolError.value = toolboxError(failure, '图片操作未完成，请重试。')
        void setCompact(null)
      }),
    ),
  ])
  for (const subscription of subscriptions) {
    if (subscription.status === 'fulfilled') {
      if (mounted) imageToolListeners.push(subscription.value)
      else subscription.value()
    }
  }
}

onMounted(() => {
  mounted = true
  if (desktop) {
    void listenToImageTools()
    void updater.start()
    void refreshSystemClock()
    void loadSystemOptions().catch(() => undefined)
    systemTimer = window.setInterval(refreshOnFocus, 3000)
  }
  window.addEventListener('focus', refreshOnFocus)
  document.addEventListener('visibilitychange', refreshOnFocus)
})

onUnmounted(() => {
  mounted = false
  for (const unlisten of imageToolListeners.splice(0)) unlisten()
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

  <div v-else class="toolbox-shell" :class="{ 'is-desktop': desktop }">
    <ToolboxSidebar
      :page="page"
      :desktop="desktop"
      :running="running"
      :mouse-macro-active="mouseMacroActive"
      @change="page = $event"
    />
    <main class="toolbox-workspace">
      <ToolboxTitlebar :title="pageNames[page]" :desktop="desktop" :updater="updater" />
      <div v-if="(running || mouseMacroActive) && page !== 'clicker'" class="toolbox-page-actions">
        <button
          v-if="running"
          type="button"
          class="toolbox-button"
          :disabled="!canStop"
          @click="stop"
        >
          {{ stopping ? '停止中…' : '停止连点' }}
        </button>
        <button
          v-else
          type="button"
          class="toolbox-button"
          :disabled="!canStopMouseMacro"
          @click="stopMouseMacro"
        >
          停止鼠标录制或播放
        </button>
      </div>

      <div class="toolbox-content">
        <div v-if="imageToolError" class="toolbox-paper image-tool-error">
          <p class="toolbox-warning" role="alert">{{ imageToolError }}</p>
          <button type="button" class="toolbox-button" @click="imageToolError = ''">知道了</button>
        </div>
        <section v-if="page === 'clock'" class="clock-workspace" aria-label="时间和小钟">
          <div class="clock-intro">
            <p class="toolbox-muted">你的时间，不随系统走。</p>
            <TaskbarModeButtons
              ref="taskbar-controls"
              :desktop="desktop"
              :ready="taskbarReady"
              :busy="compactBusy"
              @select="setCompact"
            />
          </div>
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
        </section>

        <div v-else-if="page === 'clicker'" class="clock-workspace">
          <AutoClickerPanel
            :desktop="desktop"
            :controller="clicker"
            :mouse-macro-active="mouseMacroActive"
            @shortcuts="page = 'settings'"
          />
          <MouseMacroPanel
            :desktop="desktop"
            :controller="mouseMacro"
            :clicker-running="running || clickerPending === 'start'"
          />
        </div>
        <CaptureWorkspace
          v-else-if="page === 'capture'"
          :desktop="desktop"
          :controller="capture"
          @translate="translateSelection"
        />
        <PinWorkspace v-else-if="page === 'pin'" :desktop="desktop" />
        <TranslationWorkspace
          v-else-if="page === 'translate'"
          :controller="translation"
          @settings="openTranslationSettings"
        />
        <template v-else>
          <AppearanceSettings :desktop="desktop" :startup="startup" />
          <AppUpdateSettings :desktop="desktop" :controller="updater" />
          <TranslationSettings :controller="translation" />
          <ShortcutSettings :desktop="desktop" :clicker-running="running" />
        </template>
      </div>
    </main>
  </div>
</template>

<style scoped>
.clock-workspace {
  max-width: 680px;
}

.image-tool-error {
  display: flex;
  gap: 10px;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 10px;
}

.image-tool-error button {
  flex: none;
}

.clock-intro {
  display: flex;
  flex-wrap: wrap;
  gap: 7px 12px;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 12px;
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
</style>
