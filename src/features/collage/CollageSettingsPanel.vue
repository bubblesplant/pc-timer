<script setup vapor lang="ts">
import type { CollageAsset, CollageSettings } from './draft'
import type { Alignment, Axis, Insets, LayoutGeometry } from './layout'
import type { OutputAction, OutputFormat } from './useCollageWorkspace'
import { computed, ref } from 'vue'
import { assetSize, resizeCanvas } from './draft'
import { alignPlacements, distributePlacements, gridPlacements } from './freeLayout'

const props = defineProps<{
  settings: CollageSettings
  geometry: LayoutGeometry
  assets: CollageAsset[]
  selected: string[]
  background: string | null
  disabled: boolean
  busy: string | null
  closeAfterCopy: boolean
  closeAfterSave: boolean
}>()

const emit = defineEmits<{
  edit: [settings: CollageSettings]
  output: [action: OutputAction, format: OutputFormat]
  closeAfter: [action: 'copy' | 'save', enabled: boolean]
}>()

const dimensions = { width: '宽度', height: '高度' } as const
const edges = { top: '上', right: '右', bottom: '下', left: '左' } as const
const backgroundOptions = {
  transparent: '透明',
  automatic: '图像边缘色',
  white: '白色',
  black: '黑色',
  custom: '自定义',
} as const
const numberFormat = new Intl.NumberFormat('zh-CN')
const format = ref<OutputFormat>('png')
const mode = computed(() => props.settings.mode)
const alignLabels = computed(() =>
  mode.value === 'horizontal'
    ? ({ start: '顶部', center: '居中', end: '底部' } as const)
    : ({ start: '左侧', center: '居中', end: '右侧' } as const),
)
const uniformPadding = computed(() => {
  const { top, right, bottom, left } = props.settings.padding
  return top === right && right === bottom && bottom === left ? top : null
})
const canLock = computed(
  () => props.settings.fixedWidth !== null && props.settings.fixedHeight !== null,
)
const canOutput = computed(
  () => !props.disabled && props.geometry.layers.length > 0 && !props.geometry.issue,
)
const selectedPlacements = computed(() => props.selected.filter((id) => props.settings.free[id]))

function update(partial: Partial<CollageSettings>) {
  emit('edit', { ...props.settings, ...partial })
}

function integer(event: Event, current: number | null, minimum: number) {
  const input = event.target as HTMLInputElement
  const value = input.value === '' && !input.validity.badInput ? null : Number(input.value)
  const next =
    value === null || (Number.isSafeInteger(value) && value >= minimum && !input.validity.badInput)
      ? value
      : current
  input.value = next === null ? '' : String(next)
  return next
}

function setDimension(axis: keyof typeof dimensions, event: Event) {
  const current = axis === 'width' ? props.settings.fixedWidth : props.settings.fixedHeight
  emit('edit', resizeCanvas(props.settings, axis, integer(event, current, 1)))
}

function toggleRatio(event: Event) {
  const { fixedWidth, fixedHeight } = props.settings
  const checked = (event.target as HTMLInputElement).checked
  update({ lockedRatio: checked && fixedWidth && fixedHeight ? fixedWidth / fixedHeight : null })
}

function setGap(event: Event, key?: string) {
  const current = key
    ? (props.settings.individualGaps?.[key] ?? props.settings.gap)
    : props.settings.gap
  const gap = integer(event, current, 0) ?? current
  const input = event.target as HTMLInputElement
  input.value = String(gap)
  if (key) update({ individualGaps: { ...props.settings.individualGaps, [key]: gap } })
  else update({ gap })
}

function setGapMode(event: Event) {
  update({ individualGaps: (event.target as HTMLInputElement).value === 'individual' ? {} : null })
}

function setPadding(event: Event, edge?: keyof Insets) {
  const current = edge ? props.settings.padding[edge] : uniformPadding.value
  const value = integer(event, current, 0)
  if (value === null && current === null) return
  const pixels = value ?? current ?? 0
  const input = event.target as HTMLInputElement
  input.value = String(pixels)
  update({
    padding: edge
      ? { ...props.settings.padding, [edge]: pixels }
      : { top: pixels, right: pixels, bottom: pixels, left: pixels },
  })
}

function setBackground(event: Event) {
  update({ background: (event.target as HTMLSelectElement).value as CollageSettings['background'] })
}

function align(axis: Axis, alignment: Alignment) {
  update({ free: alignPlacements(props.settings.free, selectedPlacements.value, axis, alignment) })
}

function distribute(axis: Axis) {
  update({ free: distributePlacements(props.settings.free, selectedPlacements.value, axis) })
}

function grid() {
  const { free, gap } = props.settings
  update({ free: gridPlacements(props.assets.map(assetSize), free, gap) })
}
</script>

<template>
  <aside class="collage-settings" aria-labelledby="collage-settings-heading">
    <header class="collage-pane-heading">
      <h2 id="collage-settings-heading">画布</h2>
    </header>
    <fieldset class="collage-settings-fields" :disabled="disabled">
      <section class="collage-setting-group">
        <h3>尺寸</h3>
        <div class="collage-field-pair">
          <label v-for="(label, axis) in dimensions" :key="axis" class="collage-field">
            {{ label }}
            <input
              type="number"
              :value="(axis === 'width' ? settings.fixedWidth : settings.fixedHeight) ?? ''"
              placeholder="自动"
              min="1"
              step="1"
              @change="setDimension(axis, $event)"
            />
          </label>
        </div>
        <label class="collage-checkbox">
          <input
            type="checkbox"
            :checked="settings.lockedRatio !== null"
            :disabled="!canLock"
            @change="toggleRatio"
          />
          <span>锁定宽高比</span>
        </label>
      </section>

      <section v-if="mode !== 'free'" class="collage-setting-group">
        <h3>对齐</h3>
        <div class="collage-segmented" role="group" aria-label="图片对齐">
          <button
            v-for="(label, option) in alignLabels"
            :key="option"
            type="button"
            :aria-pressed="settings.alignment === option"
            @click="update({ alignment: option })"
          >
            {{ label }}
          </button>
        </div>
      </section>

      <section class="collage-setting-group">
        <h3>{{ mode === 'free' ? '网格间距' : '图片间距' }}</h3>
        <div class="collage-field-pair">
          <label v-if="mode !== 'free'" class="collage-field">
            调整方式
            <select
              :value="settings.individualGaps === null ? 'uniform' : 'individual'"
              @change="setGapMode"
            >
              <option value="uniform">统一</option>
              <option value="individual">逐缝</option>
            </select>
          </label>
          <label class="collage-field">
            {{ settings.individualGaps && mode !== 'free' ? '默认像素' : '像素' }}
            <input type="number" :value="settings.gap" min="0" step="1" @change="setGap($event)" />
          </label>
        </div>
        <label
          v-for="(gap, index) in mode !== 'free' && settings.individualGaps ? geometry.gaps : []"
          :key="gap.key"
          class="collage-gap-field"
          :title="`${assets[index].name} / ${assets[index + 1].name}`"
        >
          <span>{{ assets[index].name }} / {{ assets[index + 1].name }}</span>
          <input
            :id="`collage-gap-${index}`"
            :aria-label="`第 ${index + 1} 处间距`"
            type="number"
            :value="gap.pixels"
            min="0"
            step="1"
            @change="setGap($event, gap.key)"
          />
        </label>
      </section>

      <section v-if="mode === 'free'" class="collage-setting-group">
        <h3>自由排列</h3>
        <button class="toolbox-button" type="button" :disabled="!assets.length" @click="grid">
          网格排列
        </button>
        <div class="collage-segmented" role="group" aria-label="所选素材的水平对齐">
          <button
            type="button"
            :disabled="selectedPlacements.length < 2"
            @click="align('x', 'start')"
          >
            靠左
          </button>
          <button
            type="button"
            :disabled="selectedPlacements.length < 2"
            @click="align('x', 'center')"
          >
            水平居中
          </button>
          <button
            type="button"
            :disabled="selectedPlacements.length < 2"
            @click="align('x', 'end')"
          >
            靠右
          </button>
        </div>
        <div class="collage-segmented" role="group" aria-label="所选素材的垂直对齐">
          <button
            type="button"
            :disabled="selectedPlacements.length < 2"
            @click="align('y', 'start')"
          >
            靠上
          </button>
          <button
            type="button"
            :disabled="selectedPlacements.length < 2"
            @click="align('y', 'center')"
          >
            垂直居中
          </button>
          <button
            type="button"
            :disabled="selectedPlacements.length < 2"
            @click="align('y', 'end')"
          >
            靠下
          </button>
        </div>
        <div class="collage-segmented" role="group" aria-label="所选素材的等距分布">
          <button type="button" :disabled="selectedPlacements.length < 3" @click="distribute('x')">
            横向等距
          </button>
          <button type="button" :disabled="selectedPlacements.length < 3" @click="distribute('y')">
            纵向等距
          </button>
        </div>
      </section>

      <section class="collage-setting-group">
        <h3>留白</h3>
        <div class="collage-field-pair">
          <label class="collage-field">
            四边像素
            <input
              type="number"
              :value="uniformPadding ?? ''"
              placeholder="各边不同"
              min="0"
              step="1"
              @change="setPadding($event)"
            />
          </label>
        </div>
        <details class="collage-more-settings">
          <summary>分别调整四边</summary>
          <div class="collage-field-pair">
            <label v-for="(label, edge) in edges" :key="edge" class="collage-field">
              {{ label }}
              <input
                type="number"
                :value="settings.padding[edge]"
                min="0"
                step="1"
                @change="setPadding($event, edge)"
              />
            </label>
          </div>
        </details>
      </section>

      <section class="collage-setting-group">
        <h3>背景</h3>
        <div class="collage-background-field">
          <select :value="settings.background" aria-label="画布背景" @change="setBackground">
            <option v-for="(label, option) in backgroundOptions" :key="option" :value="option">
              {{ label }}
            </option>
          </select>
          <input
            v-if="settings.background === 'custom'"
            type="color"
            :value="settings.customColor"
            aria-label="自定义背景色"
            @change="update({ customColor: ($event.target as HTMLInputElement).value })"
          />
          <span
            v-else
            class="collage-background-swatch"
            :style="{ background: background || undefined }"
            aria-hidden="true"
          />
        </div>
      </section>
    </fieldset>

    <footer class="collage-output">
      <div class="collage-output-size">
        <span>成图尺寸</span>
        <output aria-label="成图尺寸">{{
          assets.length
            ? `${numberFormat.format(geometry.width)} × ${numberFormat.format(geometry.height)} px`
            : '—'
        }}</output>
      </div>
      <p v-if="geometry.issue === 'too-large'" class="collage-warning" role="status">
        尺寸超限，单边至多 16,384 像素，总计至多 2,000 万像素。
      </p>
      <p v-else-if="geometry.issue === 'too-small'" class="collage-warning" role="status">
        画布空间不足。请增大画布，或减小间距和留白。
      </p>
      <div class="collage-output-actions">
        <button
          class="toolbox-button collage-emphasis"
          type="button"
          :disabled="!canOutput"
          @click="emit('output', 'copyImage', 'png')"
        >
          {{ busy === 'copyImage' ? '复制中…' : '复制整图' }}
        </button>
        <button
          class="toolbox-button"
          type="button"
          :disabled="!canOutput"
          @click="emit('output', 'annotate', 'png')"
        >
          {{ busy === 'annotate' ? '合成中…' : '继续标注' }}
        </button>
        <button
          class="toolbox-button"
          type="button"
          :disabled="!canOutput"
          @click="emit('output', 'saveImage', background ? format : 'png')"
        >
          {{ busy === 'saveImage' ? '保存中…' : '保存图片' }}
        </button>
        <select
          aria-label="保存图片格式"
          :value="background ? format : 'png'"
          :disabled="!background || disabled"
          @change="format = ($event.target as HTMLSelectElement).value as OutputFormat"
        >
          <option value="png">PNG</option>
          <option v-if="background" value="jpeg">JPEG</option>
        </select>
      </div>
      <details class="collage-more-settings">
        <summary>输出后关闭</summary>
        <label class="collage-checkbox">
          <input
            type="checkbox"
            :checked="closeAfterCopy"
            :disabled="disabled"
            @change="emit('closeAfter', 'copy', ($event.target as HTMLInputElement).checked)"
          />
          <span>复制后关闭</span>
        </label>
        <label class="collage-checkbox">
          <input
            type="checkbox"
            :checked="closeAfterSave"
            :disabled="disabled"
            @change="emit('closeAfter', 'save', ($event.target as HTMLInputElement).checked)"
          />
          <span>保存后关闭</span>
        </label>
      </details>
    </footer>
  </aside>
</template>
