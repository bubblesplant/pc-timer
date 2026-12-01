import { expect, it, vi } from 'vite-plus/test'
import { effectScope } from 'vue'
import { usePngPreview } from './usePngPreview'

it('revokes replaced, outdated, and unmounted PNG URLs without replacing the active preview', () => {
  const revoke = vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined)
  const scope = effectScope()
  try {
    const preview = scope.run(usePngPreview)!
    preview.replace('blob:first')
    preview.replace('blob:outdated', false)
    expect(preview.url.value).toBe('blob:first')
    preview.replace('blob:second')
    expect(preview.url.value).toBe('blob:second')
    scope.stop()
    preview.replace('blob:late')

    expect(preview.url.value).toBe('')
    expect(revoke.mock.calls).toEqual([
      ['blob:outdated'],
      ['blob:first'],
      ['blob:second'],
      ['blob:late'],
    ])
  } finally {
    scope.stop()
    revoke.mockRestore()
  }
})
