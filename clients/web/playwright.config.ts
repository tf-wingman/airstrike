import { defineConfig } from '@playwright/test'

const baseURL = 'http://127.0.0.1:5289'
export default defineConfig({
  testDir: 'e2e',
  workers: 2,
  use: {
    baseURL,
    viewport: { width: 1440, height: 900 },
    browserName: 'chromium',
    launchOptions: { executablePath: process.env.AIRSTRIKE_TEST_CHROMIUM },
    reducedMotion: 'reduce',
    screenshot: 'only-on-failure',
  },
  webServer: {
    command: 'npm run preview -- --host 127.0.0.1 --port 5289 --strictPort',
    url: baseURL,
  },
})
