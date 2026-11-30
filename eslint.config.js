import antfu from '@antfu/eslint-config'
import oxlint from 'eslint-plugin-oxlint'

export default antfu({
  stylistic: false,
  ignores: ['src-tauri/target/**', 'src-tauri/gen/**'],
  vue: {
    overrides: {
      'vue/html-indent': 'off',
      'vue/html-self-closing': 'off',
      'vue/singleline-html-element-content-newline': 'off',
    },
  },
}).append(...oxlint.configs['flat/recommended'])
