import type { CollageAsset, CollageSnapshot } from './draft'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { afterEach, beforeEach, expect, it, vi } from 'vite-plus/test'
import { onMounted, onUnmounted } from 'vue'
import { toolboxListen, toolboxRequest } from '../toolbox/toolboxApi'
import { emptyDraft } from './draft'
import { useCollageWorkspace } from './useCollageWorkspace'

vi.mock('@tauri-apps/api/core', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@tauri-apps/api/core')>()),
  isTauri: () => true,
}))
vi.mock('@tauri-apps/api/webview', () => ({
  getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }),
}))
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: vi.fn() }))
vi.mock('../toolbox/toolboxApi', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../toolbox/toolboxApi')>()),
  toolboxListen: vi.fn(),
  toolboxRequest: vi.fn(),
}))
vi.mock('vue', async (importOriginal) => ({
  ...(await importOriginal<typeof import('vue')>()),
  onMounted: vi.fn(),
  onUnmounted: vi.fn(),
}))

const request = vi.mocked(toolboxRequest)
const listen = vi.mocked(toolboxListen)
const closeRequested = vi.fn()

function asset(id: string): CollageAsset {
  return {
    id,
    name: id,
    source: 'file',
    edgeColor: null,
    image: { assetId: id, revision: 1, widthPx: 100, heightPx: 60 },
  }
}

function snapshot(overrides: Partial<CollageSnapshot> = {}): CollageSnapshot {
  return { assets: [], pendingIds: [], draft: null, ...overrides }
}

async function mount() {
  const controller = useCollageWorkspace()
  await vi.mocked(onMounted).mock.lastCall![0]()
  return controller
}

beforeEach(() => {
  vi.resetAllMocks()
  listen.mockResolvedValue(vi.fn())
  closeRequested.mockResolvedValue(vi.fn())
  vi.mocked(getCurrentWindow).mockReturnValue({
    onCloseRequested: closeRequested,
  } as unknown as ReturnType<typeof getCurrentWindow>)
})

afterEach(() => {
  for (const [unmount] of vi.mocked(onUnmounted).mock.calls) unmount()
})

it('retries a failed initialization without duplicating the existing event listener', async () => {
  closeRequested.mockRejectedValueOnce('无法连接窗口。')
  request.mockResolvedValueOnce(snapshot())
  const controller = await mount()

  expect(request).not.toHaveBeenCalled()
  expect(controller.error.value).toBe('无法连接窗口。')
  expect(controller.canEdit.value).toBe(false)

  await controller.connect()

  expect(listen).toHaveBeenCalledOnce()
  expect(request).toHaveBeenCalledExactlyOnceWith('collage_get')
  expect(controller.canEdit.value).toBe(true)
})

it('normalizes a recovered draft and accepts newly arrived assets once', async () => {
  const first = asset('first')
  const second = asset('second')
  const stored = snapshot({
    assets: [first, second],
    pendingIds: [first.id, second.id],
    draft: { assetIds: [first.id, first.id, 'missing'], state: { gap: 15 } },
    recoveryWarning: '缺少 1 张图片。',
  })
  request
    .mockResolvedValueOnce(stored)
    .mockResolvedValueOnce(stored)
    .mockResolvedValueOnce(undefined)
  const controller = await mount()

  expect(controller.recoveryWarning.value).toBe('缺少 1 张图片。')
  expect(controller.visibleAssets.value).toEqual([])
  controller.resolveRecovery(true)
  await vi.waitFor(() => expect(controller.busy.value).toBeNull())

  expect(controller.visibleAssets.value).toEqual([first, second])
  expect(request).toHaveBeenLastCalledWith('collage_save_draft', {
    draft: { assetIds: [first.id, second.id], state: { ...emptyDraft().state, gap: 15 } },
    acceptedIds: [first.id, second.id],
  })
})

it('keeps a canceled output editable and discards the draft through the close request', async () => {
  const first = asset('first')
  request
    .mockResolvedValueOnce(snapshot({ assets: [first], pendingIds: [first.id] }))
    .mockResolvedValueOnce(undefined)
    .mockResolvedValueOnce({ status: 'cancelled' })
    .mockResolvedValueOnce(undefined)
  const controller = await mount()

  controller.output('saveImage')
  await vi.waitFor(() => expect(controller.busy.value).toBeNull())
  expect(controller.visibleAssets.value).toEqual([first])

  const event = { preventDefault: vi.fn() }
  closeRequested.mock.lastCall![0](event)
  expect(event.preventDefault).toHaveBeenCalledOnce()
  expect(controller.closePrompt.value).toBe(true)
  controller.confirmClose(true)
  await vi.waitFor(() => expect(controller.busy.value).toBeNull())

  expect(request.mock.calls.map(([command]) => command)).toEqual([
    'collage_get',
    'collage_save_draft',
    'collage_output',
    'collage_close',
  ])
  expect(request).toHaveBeenLastCalledWith('collage_close', { discardDraft: true })
})

it('keeps an image arriving during output available for editing with automatic close enabled', async () => {
  const first = asset('first')
  const incoming = asset('incoming')
  request
    .mockResolvedValueOnce(snapshot({ assets: [first], pendingIds: [first.id] }))
    .mockResolvedValueOnce(undefined)
    .mockResolvedValueOnce({ status: 'done' })
    .mockResolvedValueOnce(snapshot({ assets: [first, incoming], pendingIds: [incoming.id] }))
  const controller = await mount()
  controller.setCloseAfter('copy', true)

  controller.output('copyImage')
  await vi.waitFor(() => expect(controller.busy.value).toBeNull())

  expect(controller.visibleAssets.value).toEqual([first, incoming])
  expect(request.mock.calls.map(([command]) => command)).toEqual([
    'collage_get',
    'collage_save_draft',
    'collage_output',
    'collage_get',
  ])
  expect(request.mock.calls[2][1]?.layers).toEqual([
    { id: 'first', x: 0, y: 0, width: 100, height: 60 },
  ])
})
