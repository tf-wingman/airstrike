import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

export default defineConfig({
  plugins: [react()],
  // The local API compares Origin with Host. Preserve both browser headers.
  server: { proxy: { '/api': { target: 'http://127.0.0.1:8711', changeOrigin: false } } },
})
