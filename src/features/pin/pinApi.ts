import type { ImageRef } from '../toolbox/toolboxApi'

export interface PinSnapshot {
  pinId: string
  revision: number
  image: ImageRef
  name: string
  locked: boolean
  alwaysOnTop: boolean
  hidden: boolean
  clickThrough: boolean
  opacity: number
  scale: number
  originalSize: boolean
}

export type PinUpdateAction =
  | { kind: 'setLocked' | 'setHidden' | 'setAlwaysOnTop' | 'setClickThrough'; value: boolean }
  | { kind: 'setOpacity' | 'setScale'; value: number }
  | { kind: 'changeOpacity'; amount: number }
  | { kind: 'scaleBy'; factor: number }
  | { kind: 'fitToScreen' | 'toggleOriginal' }

export type PinImportSource = { kind: 'clipboard' | 'files' } | { kind: 'paths'; paths: string[] }

export interface PinImportResult {
  added: number
  failed: { name: string; message: string }[]
}

export type PinManageAction = 'copy' | 'save' | 'copyAndClose' | 'addToCollage'

export const pinChanged = 'toolbox-pin-changed'
export const pinsChanged = 'toolbox-pins-changed'
