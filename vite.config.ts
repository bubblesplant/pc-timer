import Vue from '@vitejs/plugin-vue'
import { defineConfig } from 'vite-plus'

export default defineConfig({
  clearScreen: false,
  plugins: [Vue({ features: { vapor: true } })],
  server: {
    host: 'localhost',
    port: 1420,
    strictPort: true,
    watch: {
      ignored: ['**/src-tauri/**'],
    },
  },
  fmt: {
    semi: false,
    singleQuote: true,
    sortPackageJson: false,
  },
  staged: {
    '*.{js,ts,vue,json,jsonc}': 'vp check --fix',
  },
})
