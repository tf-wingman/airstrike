import { expect, it } from 'vitest'
import { parseRoute, pathFor } from './routes'

const targetId = '0194403d-3000-729d-8bc8-943947110798'

it('opens the Target index without redirecting to another Target', () => {
  expect(parseRoute('')).toEqual({ page: 'targets' })
  expect(parseRoute('#/targets')).toEqual({ page: 'targets' })
  expect(parseRoute('#/targets/' + targetId)).toMatchObject({ targetId, page: 'overview' })
})

it('preserves encoded deep links, including selections without a run', () => {
  const sub = 'button/#3/30% ✓'
  const path = pathFor(targetId, 'matrix', undefined, sub)
  expect(parseRoute(path)).toEqual({ page: 'matrix', targetId, sub })
  expect(parseRoute(pathFor(targetId, 'runs', 'run', 'job'))).toEqual({
    page: 'runs',
    targetId,
    id: 'run',
    sub: 'job',
  })
})

it('rejects unknown and malformed links', () => {
  const base = '#/targets/' + targetId
  for (const hash of [
    '#/targets/../runs',
    base + '/constructor',
    base + '/chat/%ab',
    base + '/runs/a/b/c',
  ]) {
    expect(parseRoute(hash)).toEqual({ page: 'missing' })
  }
})
