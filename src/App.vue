<script setup vapor lang="ts">
import type { ToolboxPage } from './features/toolbox/toolboxApi'
import { isTauri } from '@tauri-apps/api/core'
import { computed, nextTick, onMounted, onUnmounted, ref, useTemplateRef } from 'vue'
import AutoClickerPanel from './features/auto-clicker/AutoClickerPanel.vue'
import { useAutoClicker } from './features/auto-clicker/useAutoClicker'
import CaptureWorkspace from './features/capture/CaptureWorkspace.vue'
import { useCaptureWorkspace } from './features/capture/useCaptureWorkspace'
import HomeClockCard from './features/clocks/HomeClockCard.vue'
import SystemClockCard from './features/clocks/SystemClockCard.vue'
import { useClockTick } from './features/clocks/useClockTick'
import { useHomeTimeZone } from './features/clocks/useHomeTimeZone'
import { useSystemTimeZone } from './features/clocks/useSystemTimeZone'
import TaskbarClock from './features/taskbar/TaskbarClock.vue'
import TaskbarModeButtons from './features/taskbar/TaskbarModeButtons.vue'
import { useTaskbarClock } from './features/taskbar/useTaskbarClock'
import TimeZoneDialog from './features/time-zone/TimeZoneDialog.vue'
import ShortcutSettings from './features/toolbox/ShortcutSettings.vue'
import ToolboxSidebar from './features/toolbox/ToolboxSidebar.vue'
import TranslationSettings from './features/translate/TranslationSettings.vue'
import TranslationWorkspace from './features/translate/TranslationWorkspace.vue'
import { useTranslation } from './features/translate/useTranslation'
import AppUpdateDialog from './features/update/AppUpdateDialog.vue'
import AppUpdateSettings from './features/update/AppUpdateSettings.vue'
import { useAppUpdate } from './features/update/useAppUpdate'

const desktop = isTauri()
const page = ref<ToolboxPage>('clock')
const notice = ref('')
const timeZoneDialog = useTemplateRef('time-zone-dialog')
const taskbarClock = useTemplateRef('taskbar-clock')
const taskbarControls = useTemplateRef('taskbar-controls')
const clicker = useAutoClicker(desktop)
const { running, stopping, canStop, stop } = clicker
const capture = useCaptureWorkspace(desktop)
const translation = useTranslation(desktop)
const updater = useAppUpdate(desktop)
const updateDialog = useTemplateRef('update-dialog')
const {
  available: availableUpdate,
  pending: pendingUpdate,
  installProgress,
  downloadPercent,
} = updater
const installingUpdate = computed(() => pendingUpdate.value === 'install')
const showUpdateShortcut = computed(
  () => installingUpdate.value || (availableUpdate.value !== null && page.value !== 'settings'),
)
const updateShortcutLabel = computed(() => {
  if (!installingUpdate.value) return '更新'
  if (installProgress.value?.phase === 'verifying') return '校验中…'
  if (installProgress.value?.phase === 'installing') return '安装中…'
  return downloadPercent.value === undefined ? '下载中…' : `下载 ${downloadPercent.value}%`
})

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

function openTimeZoneDialog(target: 'home' | 'system') {
  if (!compactBusy.value) {
    timeZoneDialog.value?.open(target)
  }
}

function openUpdateDialog() {
  updateDialog.value?.open()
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

onMounted(() => {
  if (desktop) {
    void updater.start()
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

  <div v-else class="toolbox-shell">
    <ToolboxSidebar :page="page" :running="running" @change="page = $event" />
    <main class="toolbox-content">
      <header class="toolbox-page-heading">
        <h1>{{ pageNames[page] }}</h1>
        <div v-if="showUpdateShortcut || (running && page !== 'clicker')" class="heading-actions">
          <button
            v-if="showUpdateShortcut"
            type="button"
            class="toolbox-button update-shortcut"
            aria-haspopup="dialog"
            :title="availableUpdate ? `查看 v${availableUpdate.version} 更新` : undefined"
            @click="openUpdateDialog"
          >
            <svg viewBox="0 0 24 24" fill="none" aria-hidden="true">
              <path d="m7 11 5-5 5 5M12 6v12" />
            </svg>
            {{ updateShortcutLabel }}
          </button>
          <button
            v-if="running && page !== 'clicker'"
            type="button"
            class="toolbox-button"
            :disabled="!canStop"
            @click="stop"
          >
            {{ stopping ? '停止中…' : '停止连点' }}
          </button>
        </div>
      </header>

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
        <AutoClickerPanel :desktop="desktop" :controller="clicker" @shortcuts="page = 'settings'" />
      </div>
      <CaptureWorkspace
        v-else-if="page === 'capture'"
        :desktop="desktop"
        :controller="capture"
        @translate="translateSelection"
      />
      <section v-else-if="page === 'pin'" class="toolbox-paper toolbox-planned">
        <h2>静态贴图</h2>
        <p class="toolbox-muted">从截图工具条点击「贴到桌面」，即可打开独立置顶的图片窗口。</p>
        <div>
          <button type="button" class="toolbox-button" @click="page = 'capture'">
            前往截图标注
          </button>
        </div>
        <strong>计划中</strong>
        <p class="toolbox-muted">更多贴图类型、贴图分组和独立拼图将在第二批交付。</p>
      </section>
      <TranslationWorkspace
        v-else-if="page === 'translate'"
        :controller="translation"
        @settings="openTranslationSettings"
      />
      <template v-else>
        <AppUpdateSettings
          :desktop="desktop"
          :controller="updater"
          @show-update="openUpdateDialog"
        />
        <TranslationSettings :controller="translation" />
        <ShortcutSettings :desktop="desktop" :clicker-running="running" />
      </template>
    </main>
    <AppUpdateDialog
      v-if="availableUpdate || installingUpdate"
      ref="update-dialog"
      :controller="updater"
    />
  </div>
</template>

<style scoped>
.heading-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
}

.update-shortcut {
  min-height: 30px;
  padding-inline: 8px 11px;
  border-color: #e4cdeb;
  border-radius: 999px;
  background: #f7ebfa;
  color: var(--primary-ink);
  font-variant-numeric: tabular-nums;
}

.update-shortcut svg {
  width: 15px;
  height: 15px;
}

.clock-workspace {
  max-width: 680px;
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
