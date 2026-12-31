// @vitest-environment jsdom
import { cleanup, render } from '@testing-library/react'
import { afterEach, expect, test } from 'vitest'
import { JsonLiteral } from './JsonLiteral'

afterEach(cleanup)

test.each([
  ['40', 'number'], ['"40"', 'string'], ['"null"', 'string'],
  ['true', 'constant'], ['false', 'constant'], ['null', 'constant'],
  ['Missing', 'neutral'], ['"Missing"', 'string'],
])('retains the displayed literal %s and its role', (text, role) => {
  const { container } = render(<JsonLiteral>{text}</JsonLiteral>)
  const code = container.querySelector('code')!
  expect(code.textContent).toBe(text)
  expect(code.className).toBe('syntax-' + role)
})

test('distinguishes nested keys and values without reformatting or interpreting HTML', () => {
  const text = '{\n  "id": 9007199254740993,\n  "values": ["<i> \\"key\\": null", -2.5e+22, false]\n}'
  const { container } = render(<JsonLiteral block>{text}</JsonLiteral>)
  const pre = container.querySelector('pre')!
  expect(pre.textContent).toBe(text)
  expect(pre.querySelector('i')).toBeNull()
  expect(Array.from(pre.querySelectorAll('span'), tag => tag.className)).toEqual([
    'syntax-keyword', 'syntax-number', 'syntax-keyword', 'syntax-string', 'syntax-number', 'syntax-constant',
  ])
})
