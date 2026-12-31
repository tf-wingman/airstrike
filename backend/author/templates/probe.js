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
      fs.appendFileSync(file, JSON.stringify(event) + '\n')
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
    this._info.skip(true, reason)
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
