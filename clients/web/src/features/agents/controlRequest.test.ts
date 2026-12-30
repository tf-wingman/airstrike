import { expect, it } from 'vitest'
import { controlRequest } from './controlRequest'
import examples from './controlRequests.json'

it('matches only a complete instruction for the selected control kind', () => {
  const controls = ['cell', 'row', 'host', 'resource', 'case', 'agent', 'campaign', 'program']
  for (const [action, accepts, request] of examples) {
    if (accepts === null || request === null) throw new Error('Invalid control example')
    expect(controlRequest(request), request).toBe(action ?? undefined)
    for (const kind of controls) {
      const valid = accepts === '*' || accepts.split(' ').includes(kind)
      expect(controlRequest(request, kind), kind + ' · ' + request).toBe(valid ? action : undefined)
    }
    for (const kind of ['', 'matrix', 'run', 'job', 'unknown']) {
      expect(controlRequest(request, kind), kind + ' · ' + request).toBeUndefined()
    }
  }
})
