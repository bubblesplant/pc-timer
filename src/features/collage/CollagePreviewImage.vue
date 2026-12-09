<script setup vapor lang="ts">
import type { ImageRef } from '../toolbox/toolboxApi'
import { ref, watch } from 'vue'
import { usePngPreview } from '../capture/usePngPreview'
import { readImageUrl } from '../toolbox/toolboxApi'

const props = defineProps<{ image: ImageRef; retry: number }>()
const emit = defineEmits<{ failed: [failed: boolean] }>()
const { url, replace } = usePngPreview()
const failed = ref(false)

function setFailed(value: boolean) {
  failed.value = value
  emit('failed', value)
}

watch(
  [() => props.image.assetId, () => props.image.revision, () => props.retry],
  async (_next, _last, cleanup) => {
    const image = props.image
    let outdated = false
    cleanup(() => {
      outdated = true
    })
    setFailed(false)
    replace()
    const next = await readImageUrl(image, 'preview', 1920).catch(() => '')
    replace(next, !outdated)
    if (!outdated && !next) setFailed(true)
  },
  { immediate: true },
)
</script>

<template>
  <img v-if="url && !failed" :src="url" alt="" draggable="false" @error="setFailed(true)" />
  <span v-else class="collage-missing-preview">{{ failed ? '预览失败' : '加载中…' }}</span>
</template>
