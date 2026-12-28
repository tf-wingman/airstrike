// @vitest-environment jsdom
import { cleanup, render } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'
import { Output, displayOutput, searchPattern } from './output'

afterEach(cleanup)

describe('worker output', () => {
  it('shows control sequences literally while preserving tabs and newlines', () => {
    expect(displayOutput('\x1b[2J\x9b!\r\tpath/\u202eexe\u2069\n')).toBe(
      '\\x1b[2J\\x9b!\\x0d\tpath/\\u202eexe\\u2069\n',
    )
    expect(displayOutput('one\u2028two\u2029three')).toBe('one\\u2028two\\u2029three')
  })

  it('renders markup as text and highlights the first literal match', () => {
    const text = '<img src=x>\\A(.*) + a(.*)\x07'
    const { container } = render(<Output text={text} pattern={searchPattern('a(.*)')} />)
    expect(container.querySelector('img')).toBeNull()
    expect(container.querySelectorAll('mark')).toHaveLength(1)
    expect(container.querySelector('mark')?.textContent).toBe('A(.*)')
    expect(container.textContent).toBe(displayOutput(text))
  })

  it('handles empty filters and unmatched lines without altering text', () => {
    expect(searchPattern('')).toBeNull()
    const { container } = render(<Output text="ok" pattern={searchPattern('[')} />)
    expect(container.textContent).toBe('ok')
    expect(container.querySelector('mark')).toBeNull()
  })
})
