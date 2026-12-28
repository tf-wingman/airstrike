import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vitest/config'

const mark = fileURLToPath(new URL('../../assets/airstrike.svg', import.meta.url))
const proxy = {
  '/api': 'http://127.0.0.1:8484',
  '/health': 'http://127.0.0.1:8484',
}

export default defineConfig({
  base: './',
  appType: 'mpa', // Hash routes work from index.html. Missing assets keep their 404.
  server: { proxy, fs: { allow: [fileURLToPath(new URL('./', import.meta.url)), mark] } },
  preview: { proxy },
  plugins: [
    react(),
    {
      name: 'airstrike-favicon',
      transformIndexHtml() {
        return [
          {
            tag: 'link',
            attrs: {
              rel: 'icon',
              href: 'data:image/svg+xml;base64,' + readFileSync(mark).toString('base64'),
            },
          },
        ]
      },
    },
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
