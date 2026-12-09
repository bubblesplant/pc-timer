import { isTauri } from '@tauri-apps/api/core'
import { createVaporApp } from 'vue'
import App from './App.vue'
import CaptureWindow from './features/capture/CaptureWindow.vue'
import PinWindow from './features/capture/PinWindow.vue'
import { initializeAppearance } from './features/toolbox/appearanceTheme'
import './style.css'
import './features/toolbox/toolbox.css'

initializeAppearance()

const query = new URLSearchParams(window.location.search)
const role = query.get('window')
const sessionId = query.get('sessionId')
const monitorId = query.get('monitorId')
const pinId = query.get('pinId')

if (isTauri() && role === 'capture' && sessionId && monitorId) {
  createVaporApp(CaptureWindow, { sessionId, monitorId }).mount('#app')
} else if (isTauri() && role === 'pin' && pinId) {
  createVaporApp(PinWindow, { pinId, controls: query.get('controls') === '1' }).mount('#app')
} else if (isTauri() && role === 'collage') {
  void import('./features/collage/CollageWindow.vue').then(({ default: CollageWindow }) => {
    createVaporApp(CollageWindow).mount('#app')
  })
} else {
  createVaporApp(App).mount('#app')
}
