import { expect, it } from 'vitest'
import { validateProgram } from './ProgramFields'

it('requires explicit cases for nonzero recovery retries and keeps limits bounded', () => {
  const recovery = (content: string) =>
    validateProgram({
      key: 'remedy',
      kind: 'recovery',
      name: 'Recovery',
      parent: 'recovery_procedure',
      active: true,
      content,
    })
  expect(recovery('{"max_retries":0}')).toBeUndefined()
  expect(recovery('{"max_retries":1}')).toContain('one case')
  expect(recovery('{"max_retries":1,"cases":["allowed"]}')).toBeUndefined()
  expect(recovery('{"max_retries":4,"cases":["allowed"]}')).toContain('three retries')
  expect(recovery('{"cases":[1]}')).toContain('array of strings')
  expect(recovery('null')).toContain('JSON object')
})
