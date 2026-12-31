// Use the worker's Chromium installation or the standard Playwright bundle.
const { existsSync } = require('node:fs')
const executablePath = '/usr/bin/chromium'
module.exports = {
  testDir: '.',
  use: { launchOptions: existsSync(executablePath) ? { executablePath } : {} },
}
