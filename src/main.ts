import { isTauri } from '@tauri-apps/api/core'
import { createVaporApp } from 'vue'
import App from './App.vue'
import PinWindow from './features/capture/PinWindow.vue'
import { initializeAppearance } from './features/toolbox/appearanceTheme'
import './style.css'
import './features/toolbox/toolbox.css'

initializeAppearance()

const query = new URLSearchParams(window.location.search)
const role = query.get('window')
const pinId = query.get('pinId')

if (isTauri() && role === 'pin' && pinId) {
  createVaporApp(PinWindow, { pinId, controls: query.get('controls') === '1' }).mount('#app')
} else if (isTauri() && role === 'collage') {
  void import('./features/collage/CollageWindow.vue').then(({ default: CollageWindow }) => {
    createVaporApp(CollageWindow).mount('#app')
  })
} else {
  createVaporApp(App).mount('#app')
}
