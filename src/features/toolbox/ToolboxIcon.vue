<script setup vapor lang="ts">
defineProps<{ name: string }>()

const paths: Record<string, string> = {
  clock: 'M12 22a10 10 0 1 0 0-20 10 10 0 0 0 0 20Zm0-15v5h4',
  clicker: 'M12 22a7 7 0 0 0 7-7V9A7 7 0 0 0 5 9v6a7 7 0 0 0 7 7Zm0-19v6',
  capture:
    'M8 3H4a1 1 0 0 0-1 1v4m13-5h4a1 1 0 0 1 1 1v4m0 8v4a1 1 0 0 1-1 1h-4m-8 0H4a1 1 0 0 1-1-1v-4m4-9h10v10H7z',
  longshot: 'M12 3v18M8 7l4-4 4 4m-8 10 4 4 4-4M5 5H4v14h1m14-14h1v14h-1',
  video: 'M15 9l6-3v12l-6-3M4 6h10a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1Z',
  pin: 'M4 4h16a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1Zm-1 12 5-5 4 4 3-3 6 6M16 8h.01',
  pushpin: 'M12 15v7M7 3h10m-9 0v7l-3 3v2h14v-2l-3-3V3',
  collage: 'M3 4h18v16H3zM11 4v16M11 12h10',
  translate: 'M3 5h12m-6-3v3m3 0c-1 5-4 8-9 11m2-8c1 3 3 5 6 7m1 6 5-12 5 12m-8-4h6',
  settings:
    'm9 4 1-2h4l1 2 2 1 2-.2 2 3.4-1 1.8v2l1 1.8-2 3.4-2-.2-2 1-1 2h-4l-1-2-2-1-2 .2-2-3.4L4 12v-2L3 8.2l2-3.4 2 .2 2-1Zm6 7a3 3 0 1 0-6 0 3 3 0 0 0 6 0Z',
  rectangle: 'M4 4h16v16H4z',
  move: 'M12 3v18M3 12h18M9 6l3-3 3 3M9 18l3 3 3-3M6 9l-3 3 3 3m12-6 3 3-3 3',
  grip: 'M9 6h.01M15 6h.01M9 12h.01M15 12h.01M9 18h.01M15 18h.01',
  arrow: 'M4 20 19 5m-8 0h8v8',
  pen: 'm4 17-1 4 4-1L21 6l-3-3L4 17Zm12-12 3 3',
  text: 'M5 7V4h14v3M12 4v16m-4 0h8',
  mosaic: 'M3 3h6v6H3zm12 0h6v6h-6zM9 9h6v6H9zM3 15h6v6H3zm12 0h6v6h-6z',
  undo: 'M3 10h11a5 5 0 0 1 0 10h-4M8 5l-5 5 5 5',
  redo: 'M21 10H10a5 5 0 0 0 0 10h4m2-15 5 5-5 5',
  close: 'm6 6 12 12M18 6 6 18',
  check: 'm5 12 4 4L19 6',
  more: 'M5 12h.01M12 12h.01M19 12h.01',
  sparkle:
    'M12 2c.9 6.2 3.8 9.1 10 10-6.2.9-9.1 3.8-10 10C11.1 15.8 8.2 12.9 2 12c6.2-.9 9.1-3.8 10-10Z',
}
</script>

<template>
  <svg viewBox="0 0 24 24" fill="none" aria-hidden="true" focusable="false">
    <path :d="paths[name]" />
  </svg>
</template>
