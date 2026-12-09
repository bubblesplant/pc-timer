<script setup vapor lang="ts">
import type { CollageAsset } from './draft'
import { ref } from 'vue'
import CaptureThumbnail from '../capture/CaptureThumbnail.vue'
import ToolboxIcon from '../toolbox/ToolboxIcon.vue'

const props = defineProps<{
  assets: CollageAsset[]
  selected: string[]
  disabled: boolean
}>()

const emit = defineEmits<{
  files: []
  clipboard: []
  capture: []
  select: [id: string, modifiers: { toggle: boolean; range: boolean }]
  reorder: [ids: string[]]
  remove: []
}>()

const sources = { file: '本地图片', clipboard: '剪贴板', capture: '截图', pin: '贴图' }
const dragging = ref<string | null>(null)
const destination = ref<{ id: string; after: boolean } | null>(null)

function assetInfo(asset: CollageAsset) {
  return `${sources[asset.source]} · ${asset.image.widthPx}×${asset.image.heightPx}`
}

function select(id: string, event: MouseEvent) {
  emit('select', id, { toggle: event.ctrlKey || event.metaKey, range: event.shiftKey })
}

function startDrag(id: string, event: DragEvent) {
  if (!event.dataTransfer || props.disabled) {
    event.preventDefault()
    return
  }
  event.dataTransfer.effectAllowed = 'move'
  event.dataTransfer.setData('application/x-pc-timer-collage', id)
  dragging.value = id
}

function dragOver(id: string, event: DragEvent) {
  if (!dragging.value || dragging.value === id || props.disabled) {
    destination.value = null
    return
  }
  event.preventDefault()
  if (event.dataTransfer) event.dataTransfer.dropEffect = 'move'
  const row = (event.currentTarget as HTMLElement).getBoundingClientRect()
  destination.value = { id, after: event.clientY > row.top + row.height / 2 }
}

function endDrag() {
  dragging.value = null
  destination.value = null
}

function drop(event: DragEvent) {
  const id = dragging.value
  const target = destination.value
  endDrag()
  if (!id || !target || props.disabled) return
  event.preventDefault()
  const ids = props.assets.map((asset) => asset.id).filter((assetId) => assetId !== id)
  const index = ids.indexOf(target.id)
  if (index === -1) return
  ids.splice(index + Number(target.after), 0, id)
  emit('reorder', ids)
}

function moveWithKeyboard(id: string, event: KeyboardEvent) {
  if (props.disabled || !event.altKey || !['ArrowUp', 'ArrowDown'].includes(event.key)) return
  event.preventDefault()
  const ids = props.assets.map((asset) => asset.id)
  const index = ids.indexOf(id)
  const target = index + (event.key === 'ArrowUp' ? -1 : 1)
  if (target < 0 || target >= ids.length) return
  ids.splice(index, 1)
  ids.splice(target, 0, id)
  emit('reorder', ids)
}
</script>

<template>
  <aside class="collage-assets" aria-labelledby="collage-assets-heading">
    <header class="collage-pane-heading">
      <h2 id="collage-assets-heading">素材 <span>{{ assets.length }}</span></h2>
      <button
        class="collage-icon-button"
        type="button"
        aria-label="移除所选素材"
        title="移除所选素材（Delete）"
        :disabled="disabled || !selected.length"
        @click="emit('remove')"
      >
        <ToolboxIcon name="close" />
      </button>
    </header>

    <div class="collage-import-actions">
      <button
        class="toolbox-button collage-emphasis"
        type="button"
        :disabled="disabled"
        @click="emit('files')"
      >
        打开图片
      </button>
      <button
        class="toolbox-button"
        type="button"
        :disabled="disabled"
        title="粘贴图片（Ctrl+V）"
        @click="emit('clipboard')"
      >
        剪贴板
      </button>
      <button
        class="toolbox-button"
        type="button"
        :disabled="disabled"
        title="新建截图（Alt+D）"
        @click="emit('capture')"
      >
        新建截图
      </button>
    </div>

    <ul v-if="assets.length" class="collage-asset-list" aria-label="素材列表" @drop="drop">
      <li
        v-for="asset in assets"
        :key="asset.id"
        class="collage-asset-row"
        :class="{
          'is-dragging': dragging === asset.id,
          'is-before': destination?.id === asset.id && !destination.after,
          'is-after': destination?.id === asset.id && destination.after,
        }"
        :draggable="!disabled"
        @dragstart="startDrag(asset.id, $event)"
        @dragover="dragOver(asset.id, $event)"
        @dragend="endDrag"
      >
        <button
          class="collage-asset-button"
          type="button"
          :aria-pressed="selected.includes(asset.id)"
          :disabled="disabled"
          :title="`${asset.name} · ${sources[asset.source]} · 拖动或按 Alt+↑/↓ 排序`"
          @click="select(asset.id, $event)"
          @keydown="moveWithKeyboard(asset.id, $event)"
        >
          <span class="collage-thumbnail"><CaptureThumbnail :image="asset.image" /></span>
          <span class="collage-asset-info">
            <strong>{{ asset.name }}</strong>
            <small>{{ assetInfo(asset) }}</small>
          </span>
          <ToolboxIcon class="collage-asset-grip" name="grip" />
        </button>
      </li>
    </ul>
  </aside>
</template>
