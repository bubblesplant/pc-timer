import Vue from '@vitejs/plugin-vue'
import { defineConfig } from 'vite-plus'

export default defineConfig({
  clearScreen: false,
  plugins: [Vue()],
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
    '*.{js,ts,vue,json,jsonc,css,html,md,yml,yaml}': 'vp check --fix',
    '{src-tauri/**/*.{rs,toml},rust-toolchain.toml,rustfmt.toml,.rustfmt.toml}': () =>
      'vp run check:rust-format',
  },
})
