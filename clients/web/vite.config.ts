import { readFileSync } from 'node:fs'
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vitest/config'

const proxy = {
  '/api': 'http://127.0.0.1:8484',
  '/health': 'http://127.0.0.1:8484',
}

export default defineConfig({
  base: './',
  appType: 'mpa', // Hash routes work from index.html. Missing assets keep their 404.
  server: { proxy },
  preview: { proxy },
  plugins: [
    react(),
    {
      name: 'bundle-font-licenses',
      generateBundle() {
        for (const font of ['inter', 'jetbrains-mono']) {
          this.emitFile({
            type: 'asset',
            fileName: `licenses/${font}.txt`,
            source: readFileSync(`node_modules/@fontsource-variable/${font}/LICENSE`),
          })
        }
      },
    },
  ],
  test: { include: ['src/**/*.{test,spec}.{ts,tsx}'], maxWorkers: 4 },
})
