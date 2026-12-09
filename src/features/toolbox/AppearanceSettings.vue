<script setup vapor lang="ts">
import type { AppearanceTheme } from './appearanceTheme'
import type { WindowsStartupController } from './useWindowsStartup'
import { onMounted, onUnmounted, ref } from 'vue'
import { appearanceTheme, appearanceThemes, selectAppearanceTheme } from './appearanceTheme'

const props = defineProps<{ desktop: boolean; startup: WindowsStartupController }>()
const { enabled, pending, error, refresh, toggle } = props.startup
const themeSaveFailed = ref(false)

function chooseTheme(next: AppearanceTheme) {
  themeSaveFailed.value = !selectAppearanceTheme(next)
}

onMounted(() => {
  if (props.desktop) {
    void refresh()
    window.addEventListener('focus', refresh)
  }
})

onUnmounted(() => window.removeEventListener('focus', refresh))
</script>

<template>
  <section class="toolbox-paper appearance-settings" aria-labelledby="appearance-heading">
    <h2 id="appearance-heading">外观与启动</h2>

    <fieldset class="appearance-themes">
      <legend>主题</legend>
      <div class="appearance-theme-grid">
        <label v-for="theme in appearanceThemes" :key="theme.id" class="appearance-option">
          <input
            type="radio"
            name="appearance-theme"
            :value="theme.id"
            :checked="appearanceTheme === theme.id"
            @change="chooseTheme(theme.id)"
          />
          <span class="appearance-theme-card">
            <span class="appearance-preview" :data-theme-preview="theme.id" aria-hidden="true">
              <span class="appearance-preview-nav"></span>
              <span class="appearance-preview-panel"></span>
            </span>
            <span class="appearance-theme-label">
              <span>{{ theme.label }}</span>
              <span class="appearance-theme-mark" aria-hidden="true"></span>
            </span>
          </span>
        </label>
      </div>
    </fieldset>
    <p v-if="themeSaveFailed" class="toolbox-warning" role="status">
      当前主题已应用，本机存储不可用，重启后可能恢复默认主题。
    </p>

    <div class="appearance-startup">
      <div>
        <h3 id="startup-label">开机自启动</h3>
        <p id="startup-description" class="toolbox-muted">登录 Windows 后自动运行泡泡桌面工具。</p>
      </div>
      <div v-if="desktop && enabled !== null" class="appearance-startup-control">
        <span class="toolbox-muted" aria-hidden="true">
          {{ pending === 'write' ? '保存中…' : enabled ? '已开启' : '已关闭' }}
        </span>
        <button
          type="button"
          class="appearance-switch"
          role="switch"
          aria-labelledby="startup-label"
          aria-describedby="startup-description"
          :aria-checked="enabled"
          :aria-disabled="pending !== null || undefined"
          @click="toggle"
        ></button>
      </div>
      <span v-else-if="!desktop" class="toolbox-muted">仅桌面版</span>
      <span v-else-if="pending" class="toolbox-muted" role="status">正在读取…</span>
      <button v-else-if="error" type="button" class="toolbox-button" @click="refresh">
        重新读取
      </button>
      <p v-if="error" class="toolbox-warning appearance-startup-error" role="alert">{{ error }}</p>
    </div>
  </section>
</template>

<style scoped>
.appearance-settings {
  display: grid;
  max-width: 800px;
  gap: 14px;
  margin-bottom: 15px;
}

.appearance-themes {
  min-width: 0;
  margin: 0;
  padding: 0;
  border: 0;
}

.appearance-themes legend,
.appearance-startup h3 {
  padding: 0;
  color: var(--ink);
  font-size: 13px;
  font-weight: 650;
}

.appearance-theme-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(min(100%, 108px), 1fr));
  gap: 8px;
  margin-top: 7px;
}

.appearance-option {
  position: relative;
  min-width: 0;
  cursor: pointer;
}

.appearance-option input {
  position: absolute;
  z-index: 1;
  inset: 0;
  width: 100%;
  height: 100%;
  margin: 0;
  cursor: pointer;
  opacity: 0;
}

.appearance-theme-card {
  display: grid;
  gap: 6px;
  padding: 5px 5px 7px;
  border: 1px solid var(--paper-edge);
  border-radius: 9px;
  background: var(--paper-bright);
}

.appearance-option:hover .appearance-theme-card {
  border-color: var(--control-edge);
  background: var(--hover-surface);
}

.appearance-option input:checked + .appearance-theme-card {
  border-color: var(--accent-fill);
  box-shadow: inset 0 0 0 1px var(--accent-fill);
}

.appearance-option input:focus-visible + .appearance-theme-card {
  outline: 2px solid var(--focus-ring);
  outline-offset: 2px;
}

.appearance-preview {
  display: grid;
  height: 46px;
  grid-template-columns: 27% minmax(0, 1fr);
  overflow: hidden;
  border: 1px solid var(--toolbox-divider);
  border-radius: 5px;
  background: var(--toolbox-surface);
}

.appearance-preview-nav {
  display: grid;
  justify-items: center;
  align-content: center;
  gap: 3px;
  border-inline-end: 1px solid var(--toolbox-divider);
}

.appearance-preview-nav::before,
.appearance-preview-nav::after {
  width: 63%;
  height: 3px;
  border-radius: 2px;
  background: var(--control-edge);
  content: '';
}

.appearance-preview-nav::before {
  height: 6px;
  border: 1px solid var(--toolbox-divider);
  background: var(--toolbox-card);
}

.appearance-preview-panel {
  display: grid;
  grid-template-rows: 4px 13px;
  align-content: center;
  gap: 5px;
  padding-inline: 8px;
}

.appearance-preview-panel::before,
.appearance-preview-panel::after {
  width: 38%;
  border-radius: 2px;
  background: var(--ink);
  content: '';
}

.appearance-preview-panel::after {
  width: 100%;
  border: 1px solid var(--toolbox-divider);
  border-radius: 3px;
  background: var(--toolbox-card);
}

.appearance-theme-label {
  display: flex;
  min-height: 21px;
  gap: 4px;
  align-items: center;
  justify-content: space-between;
  padding-inline: 3px;
  font-size: 13px;
}

.appearance-theme-mark {
  display: grid;
  width: 13px;
  height: 13px;
  flex: none;
  place-items: center;
  border: 1px solid var(--control-edge);
  border-radius: 50%;
}

.appearance-option input:checked + .appearance-theme-card .appearance-theme-mark {
  border-color: var(--accent-fill);
  background: var(--accent-fill);
}

.appearance-option input:checked + .appearance-theme-card .appearance-theme-mark::after {
  width: 5px;
  height: 5px;
  border-radius: 50%;
  background: var(--accent-contrast);
  content: '';
}

.appearance-startup {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 16px;
  align-items: center;
  justify-content: space-between;
  padding-top: 12px;
  border-top: 1px solid var(--paper-edge);
}

.appearance-startup h3 {
  margin: 0 0 2px;
}

.appearance-startup-control {
  display: flex;
  flex: none;
  gap: 9px;
  align-items: center;
}

.appearance-switch {
  display: flex;
  width: 42px;
  height: 24px;
  align-items: center;
  padding: 2px;
  border: 1px solid var(--control-edge);
  border-radius: 12px;
  background: var(--paper-recessed);
}

.appearance-switch::before {
  width: 16px;
  height: 16px;
  border: 1px solid var(--control-edge);
  border-radius: 50%;
  background: var(--paper-bright);
  content: '';
}

.appearance-switch[aria-checked='true'] {
  justify-content: flex-end;
  border-color: var(--accent-fill);
  background: var(--accent-fill);
}

.appearance-switch[aria-checked='true']::before {
  border-color: transparent;
  background: var(--accent-contrast);
}

.appearance-switch[aria-disabled='true'] {
  cursor: wait;
  opacity: 0.75;
}

.appearance-startup-error {
  width: 100%;
}

@media (forced-colors: active) {
  .appearance-option input:checked + .appearance-theme-card,
  .appearance-switch[aria-checked='true'] {
    border-color: Highlight;
  }

  .appearance-option input:checked + .appearance-theme-card .appearance-theme-mark::after {
    border: 2px solid Highlight;
  }
}
</style>
