<script setup vapor lang="ts">
import type { ImageRef } from '../toolbox/toolboxApi'
import { watch } from 'vue'
import { readImageUrl } from '../toolbox/toolboxApi'
import ToolboxIcon from '../toolbox/ToolboxIcon.vue'
import { usePngPreview } from './usePngPreview'

const props = defineProps<{ image: ImageRef }>()
const { url, replace } = usePngPreview()

watch(
  [() => props.image.assetId, () => props.image.revision],
  async (_identity, _old, cleanup) => {
    const image = props.image
    let outdated = false
    cleanup(() => {
      outdated = true
    })
    replace()
    const next = await readImageUrl(image, 'thumbnail', 160).catch(() => '')
    replace(next, !outdated)
  },
  { immediate: true },
)
</script>

<template>
  <img v-if="url" :src="url" alt="" draggable="false" />
  <ToolboxIcon v-else name="capture" />
</template>
