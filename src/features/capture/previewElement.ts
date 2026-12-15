import type { ImageRef } from '../toolbox/toolboxApi'

export type PreviewElement = HTMLImageElement | HTMLCanvasElement

export interface LocalImagePreview {
  image: ImageRef
  element: HTMLCanvasElement
}

export function previewWidth(element: PreviewElement) {
  return 'naturalWidth' in element ? element.naturalWidth : element.width
}

export function previewHeight(element: PreviewElement) {
  return 'naturalHeight' in element ? element.naturalHeight : element.height
}
