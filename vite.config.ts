import { fileURLToPath } from 'node:url'

import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

// Tauri loads the dev server in development and ../dist in builds (see tauri.conf.json).
export default defineConfig({
  root: 'ui',
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: { '@': fileURLToPath(new URL('./ui/src', import.meta.url)) },
    // A linked Medina has its own node_modules. These come from ours instead: a second React
    // breaks hooks, a second Base UI can't see our contexts, and the rest only add weight.
    dedupe: ['react', 'react-dom', '@base-ui/react', 'class-variance-authority', 'cn'],
  },
  clearScreen: false,
  server: {
    port: 1421,
    strictPort: true,
    watch: { ignored: ['**/src-tauri/**'] },
  },
  build: {
    outDir: '../dist',
    emptyOutDir: true,
    // WebView2.
    target: ['es2022', 'chrome111'],
    // Vite turns `es2022` into that year's browsers for CSS too, which rewrites `light-dark()`.
    // WebView2 is evergreen, and 123 is the first Chrome with `light-dark()`.
    cssTarget: ['chrome123'],
  },
})
