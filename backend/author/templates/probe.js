// Each event belongs to exactly one native attempt.
const fs = require('node:fs')
const path = require('node:path')
const assert = require('node:assert/strict')
const { isDeepStrictEqual } = require('node:util')

class Probe {
  constructor(nativeId, row, info) {
    this.variant = row.variant
    this.inputs = row.inputs
    this.tmp = info.outputDir
    this.source = process.env.AIRSTRIKE_SOURCE || '/source'
    this.product = process.env.AIRSTRIKE_PRODUCT || '/product'
    this.fixtures = path.resolve(row.fixtures)
    this._id = nativeId
    this._info = info
    this._attempt = info.retry + 1
    this._checks = row.checks
    this._outputs = new Map()
    this._event({ started: true })
    fs.mkdirSync(this.tmp, { recursive: true })
  }

  _event(data) {
    const file = process.env.AIRSTRIKE_EVENTS
    if (file) {
      const event = { native_id: this._id, attempt: this._attempt, ...data }
      const json = JSON.stringify(event, (_key, value) => {
        if (typeof value === 'number' && (!Number.isFinite(value) ||
          (Number.isInteger(value) && !Number.isSafeInteger(value)))) {
          throw new RangeError('Observation cannot be recorded as an exact JSON number')
        }
        return value
      })
      fs.appendFileSync(file, json + '\n')
    }
  }

  capture(step, name, actual) {
    this._outputs.set(step + '.' + name, actual)
    this._event({ step_id: step, capture: name, actual })
  }

  expected(id) {
    const check = this._checks[id]
    if (!check.output) return check.expected
    assert(this._outputs.has(check.output), 'Missing earlier output')
    return this._outputs.get(check.output)
  }

  blocked(id, reason) {
    this._event({ step_id: this._checks[id].step, check_id: id, actual: null, outcome: 'blocked', reason })
    this._blocked = true
    this._info.skip(true, reason)
  }

  async failureScreenshot(page) {
    const output = process.env.AIRSTRIKE_OUTPUT
    if (!output || process.env.TEST_CAPTURE_SCREENSHOTS !== '1' || this._blocked || this._info.status === 'skipped') return
    try {
      const list = fs.readFileSync('airstrike-list.txt', 'utf8').split(/\r?\n/)
      const row = list.indexOf('[] › ' + this._id) + 1
      const slot = (row - 1) * (this._info.project.retries + 1) + this._attempt
      if (!row || slot > 6) {
        console.error('No screenshot slot for this attempt.')
        return
      }
      const image = await page.screenshot({
        type: 'png', scale: 'css', timeout: 1500,
        mask: [page.locator('input, textarea, [contenteditable], [data-private]')],
      })
      if (image.length > 3 * 1024 * 1024) {
        console.error('Screenshot exceeds the evidence limit.')
        return
      }
      const name = 'screenshot-' + row + '-' + this._attempt + '.png'
      fs.writeFileSync(path.join(output, name), image, { flag: 'wx', mode: 0o600 })
    } catch {
      // Avoid error details that may disclose page content.
      console.error('Could not save the failure screenshot.')
    }
  }

  check(id, actual, passed, trials = 0) {
    const check = this._checks[id]
    if (passed === undefined) {
      assert(check.comparison === 'eq' && check.tolerance === null, 'Provide an explicit comparison')
      passed = isDeepStrictEqual(actual, this.expected(id))
    }
    assert.equal(typeof passed, 'boolean')
    this._event({ step_id: check.step, check_id: id, actual, trials, outcome: passed ? 'passed' : 'failed' })
    assert(passed, 'Observation ' + id + ' did not match')
  }
}

module.exports = { Probe }
