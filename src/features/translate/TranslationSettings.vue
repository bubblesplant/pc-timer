<script setup vapor lang="ts">
import type { ProfileId } from './translationOptions'
import type { TranslationController } from './useTranslation'
import { computed, onMounted, ref, useTemplateRef, watch } from 'vue'
import { translationServices } from './translationOptions'

const props = defineProps<{ controller: TranslationController }>()
const {
  desktop,
  profiles,
  profileId,
  settingsPending,
  settingsError,
  translating,
  loadProfiles,
  saveModel,
  saveSecret,
  removeSecret,
} = props.controller
const active = ref<ProfileId>(profileId.value)
const credentials = {
  baidu: {
    label: 'Access Token',
    help: '填写百度智能云机器翻译的 Access Token，不是 App ID；过期后请换新的。',
  },
  google: {
    label: 'API Key',
    help: '填写已启用 Google Cloud Translation Basic API 的项目密钥。',
  },
  llm: {
    label: 'API Key',
    help: '公网模型需要填写。本机或局域网服务不要求认证时，可留空。',
  },
}

const baseUrl = ref('')
const model = ref('')
const credentialField = useTemplateRef<HTMLInputElement>('credential')
const credentialEntered = ref(false)
const feedback = ref('')
const llm = computed(() => profiles.value?.llm)
const activeCredential = computed(() => credentials[active.value])
const busy = computed(() => Boolean(settingsPending.value || translating.value))
const plainHttp = computed(() => /^http:\/\//i.test(baseUrl.value.trim()))
const modelDirty = computed(
  () =>
    baseUrl.value.trim() !== (llm.value?.baseUrl ?? '') ||
    model.value.trim() !== (llm.value?.model ?? ''),
)
const credentialsEditable = computed(() =>
  Boolean(
    desktop &&
    profiles.value &&
    !busy.value &&
    (active.value !== 'llm' || (llm.value?.baseUrl && !modelDirty.value)),
  ),
)
const hasSecret = computed(() => {
  if (active.value === 'llm') return Boolean(llm.value?.hasSecret)
  return Boolean(profiles.value?.[active.value].configured)
})

function clearCredential() {
  credentialEntered.value = false
  if (credentialField.value) credentialField.value.value = ''
}

function selectService(id: ProfileId) {
  if (active.value === id) return
  clearCredential()
  feedback.value = ''
  if (profiles.value) settingsError.value = ''
  active.value = id
}

function syncModel() {
  baseUrl.value = llm.value?.baseUrl ?? ''
  model.value = llm.value?.model ?? ''
}

async function submitModel() {
  if (busy.value || !modelDirty.value || !baseUrl.value.trim() || !model.value.trim()) return
  feedback.value = ''
  if (await saveModel(baseUrl.value.trim(), model.value.trim())) {
    syncModel()
    feedback.value = '模型配置已保存。'
  }
}

async function submitCredential() {
  const secret = credentialField.value?.value.trim()
  if (!secret || !credentialsEditable.value) return
  clearCredential()
  feedback.value = ''
  if (await saveSecret(active.value, secret)) feedback.value = '凭据已保存到 Windows 凭据管理器。'
}

async function deleteCredential() {
  if (!hasSecret.value || !credentialsEditable.value) return
  clearCredential()
  feedback.value = ''
  if (await removeSecret(active.value)) feedback.value = '已移除保存的凭据。'
}

watch([() => llm.value?.baseUrl, () => llm.value?.model], syncModel, { immediate: true })
watch(modelDirty, (dirty) => {
  if (dirty) {
    clearCredential()
    feedback.value = ''
  }
})

onMounted(() => void loadProfiles())
</script>

<template>
  <section
    id="translation-settings"
    class="toolbox-paper translation-settings"
    aria-labelledby="translation-settings-heading"
  >
    <div>
      <h2 id="translation-settings-heading">翻译服务</h2>
      <p class="toolbox-muted">配置完成后，即可在翻译页选用对应服务。</p>
    </div>

    <div class="translation-service-list" aria-label="选择要配置的服务">
      <div class="translation-settings-group" role="group" aria-label="平台 API">
        <span>平台 API</span>
        <button
          v-for="service in translationServices.slice(0, 2)"
          :key="service.id"
          type="button"
          class="toolbox-button"
          :aria-pressed="active === service.id"
          :disabled="busy"
          @click="selectService(service.id)"
        >
          {{ service.name }}
        </button>
      </div>
      <div class="translation-settings-group" role="group" aria-label="大模型">
        <span>大模型</span>
        <button
          type="button"
          class="toolbox-button"
          :aria-pressed="active === 'llm'"
          :disabled="busy"
          @click="selectService('llm')"
        >
          大模型翻译
        </button>
      </div>
    </div>

    <p v-if="settingsError" class="toolbox-warning" role="alert">{{ settingsError }}</p>
    <p v-if="!desktop" class="toolbox-muted">在 Windows 桌面版中配置翻译服务。</p>
    <p v-else-if="settingsPending === 'load'" class="toolbox-muted" role="status">
      正在读取保存的配置…
    </p>
    <template v-else-if="profiles">
      <header class="translation-form-header">
        <h3>{{ translationServices.find((service) => service.id === active)?.name }}</h3>
        <span
          class="translation-configured"
          :class="{ 'is-configured': profiles[active].configured }"
        >
          {{ profiles[active].configured ? '已配置' : '未配置' }}
        </span>
      </header>

      <form v-if="active === 'llm'" class="translation-model-form" @submit.prevent="submitModel">
        <div class="translation-model-fields">
          <label for="translation-base-url">
            接口地址（Base URL）
            <input
              id="translation-base-url"
              v-model="baseUrl"
              type="url"
              placeholder="https://api.openai.com/v1"
              :disabled="busy"
              spellcheck="false"
              autocomplete="off"
              :aria-describedby="
                plainHttp
                  ? 'translation-model-address-help translation-model-http-warning'
                  : 'translation-model-address-help'
              "
              required
            />
          </label>
          <label for="translation-model-name">
            模型名
            <input
              id="translation-model-name"
              v-model="model"
              type="text"
              placeholder="如 gpt-4o-mini"
              :disabled="busy"
              spellcheck="false"
              autocomplete="off"
              required
            />
          </label>
        </div>
        <p id="translation-model-address-help" class="toolbox-muted">
          支持 OpenAI 兼容接口。本机和局域网私有 IPv4 地址可用 HTTP，公网必须使用 HTTPS。
        </p>
        <p v-if="plainHttp" id="translation-model-http-warning" class="toolbox-warning">
          HTTP 不加密待译文字和 API Key，请仅在可信网络中使用。
        </p>
        <button
          type="submit"
          class="toolbox-button is-primary"
          :disabled="busy || !modelDirty || !baseUrl.trim() || !model.trim()"
        >
          {{ settingsPending === 'model' ? '保存中…' : '保存模型配置' }}
        </button>
      </form>

      <form class="translation-secret-form" autocomplete="off" @submit.prevent="submitCredential">
        <label for="translation-credential">
          {{ activeCredential.label }}
          <input
            id="translation-credential"
            ref="credential"
            type="password"
            autocomplete="new-password"
            :placeholder="hasSecret ? '已保存；输入新值可替换' : '粘贴你的凭据'"
            :disabled="!credentialsEditable"
            aria-describedby="translation-credential-help"
            @input="
              credentialEntered = Boolean(($event.currentTarget as HTMLInputElement).value.trim())
            "
          />
        </label>
        <p id="translation-credential-help" class="toolbox-muted">
          {{
            active === 'llm' && (!llm?.baseUrl || modelDirty)
              ? '先保存模型配置，再管理该地址的密钥。'
              : activeCredential.help
          }}
        </p>
        <div class="translation-setting-actions">
          <button
            type="submit"
            class="toolbox-button is-primary"
            :disabled="!credentialsEditable || !credentialEntered"
          >
            {{ settingsPending === 'saveSecret' ? '保存中…' : hasSecret ? '替换凭据' : '保存凭据' }}
          </button>
          <button
            v-if="hasSecret"
            type="button"
            class="toolbox-button"
            :disabled="!credentialsEditable"
            @click="deleteCredential"
          >
            {{ settingsPending === 'removeSecret' ? '移除中…' : '移除凭据' }}
          </button>
        </div>
      </form>
      <p v-if="translating" class="toolbox-muted" role="status">
        翻译进行中。完成或取消后可以修改配置。
      </p>
      <p v-else-if="feedback" class="translation-settings-feedback" role="status">{{ feedback }}</p>
      <p v-else class="toolbox-muted">
        凭据只保存在当前 Windows 用户的凭据管理器中，保存后不会显示原值。
      </p>
    </template>

    <button
      v-if="desktop && !profiles && settingsError"
      type="button"
      class="toolbox-button translation-settings-retry"
      @click="loadProfiles"
    >
      重试读取配置
    </button>
  </section>
</template>

<style scoped>
.translation-settings {
  display: grid;
  max-width: 800px;
  gap: 11px;
  margin-bottom: 15px;
  scroll-margin-block-start: 16px;
}

.translation-service-list,
.translation-settings-group,
.translation-form-header,
.translation-setting-actions {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 9px;
  align-items: center;
}

.translation-settings-group {
  padding: 5px 7px;
  border: 1px solid var(--paper-edge);
  border-radius: 8px;
  background: var(--paper-recessed);
}

.translation-settings-group span {
  padding-inline: 2px;
  color: var(--muted-ink);
  font-size: 12px;
}

.translation-form-header {
  justify-content: space-between;
  padding-top: 10px;
  border-top: 1px solid var(--paper-edge);
}

.translation-form-header h3 {
  margin: 0;
  font-size: 15px;
}

.translation-configured {
  padding: 2px 7px;
  border-radius: 4px;
  background: var(--paper-recessed);
  color: var(--muted-ink);
  font-size: 12px;
  white-space: nowrap;
}

.translation-configured.is-configured {
  background: var(--success-surface);
  color: var(--success-ink);
}

.translation-model-form,
.translation-secret-form {
  display: grid;
  min-width: 0;
  gap: 7px;
}

.translation-model-form {
  padding-bottom: 11px;
  border-bottom: 1px solid var(--paper-edge);
}

.translation-model-fields {
  display: grid;
  grid-template-columns: minmax(0, 1.6fr) minmax(0, 1fr);
  gap: 8px;
}

.translation-settings label {
  display: grid;
  gap: 4px;
  font-size: 13px;
  font-weight: 650;
}

.translation-secret-form label {
  max-width: 490px;
}

.translation-settings input {
  width: 100%;
  min-height: 34px;
  padding: 5px 8px;
  border: 1px solid var(--control-edge);
  border-radius: 7px;
  background: var(--paper-bright);
  color: var(--ink);
  font: 13px var(--numbers);
}

.translation-settings input:disabled {
  opacity: 0.6;
}

.translation-model-form button,
.translation-settings-retry {
  justify-self: start;
}

.translation-settings-feedback {
  color: var(--success-ink);
  font-size: 13px;
}

@media (max-width: 550px) {
  .translation-model-fields {
    grid-template-columns: minmax(0, 1fr);
  }
}
</style>
