import { createVaporApp } from 'vue'
import CaptureWindow from './features/capture/CaptureWindow.vue'
import { initializeAppearance } from './features/toolbox/appearanceTheme'
import './style.css'
import './features/toolbox/toolbox.css'
import './features/capture/captureEntry.css'

initializeAppearance()

createVaporApp(CaptureWindow).mount('#app')
