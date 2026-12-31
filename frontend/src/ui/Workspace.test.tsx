// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from '@testing-library/react'
import { userEvent } from '@testing-library/user-event'
import { afterEach, expect, test, vi } from 'vitest'
import { themes } from '../theme'
import type { Product } from '../types'
import { Workspace } from './Workspace'

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

function setup(mobile = false) {
  vi.stubGlobal('matchMedia', () => ({ matches: mobile, addEventListener: vi.fn(), removeEventListener: vi.fn() }))
  const props = {
    product: { id: 'viewer', name: 'Viewer' } as Product,
    section: 'suites' as const, params: { case_id: 'A' },
    products: [], navigate: vi.fn(), selectProduct: vi.fn(), theme: themes[0], setTheme: vi.fn(),
    chat: (_open: boolean, close: () => void) => <>
      <button onClick={close}>Close chat</button>
      <textarea aria-label="Message" />
    </>,
    children: <input aria-label="Draft" />,
  }
  const view = render(<Workspace {...props} />)
  return { ...view, props, user: userEvent.setup() }
}

test('keyboard users can skip navigation before the first work-area control', async () => {
  const { user } = setup()
  await user.tab()
  expect(document.activeElement).toBe(screen.getByRole('link', { name: 'Skip to work area' }))
  await user.keyboard('{Enter}')
  expect(document.activeElement).toBe(screen.getByRole('main'))
  await user.tab()
  expect(document.activeElement).toBe(screen.getByLabelText('Draft'))
})

test('collapse and palette changes preserve the message, edits and scroll position', async () => {
  const { user, props, rerender } = setup()
  const main = screen.getByRole('main')
  const toggle = screen.getByRole('button', { name: 'Coordinator' })
  await user.type(screen.getByLabelText('Draft'), 'Draft case')
  main.scrollTop = 124
  await user.click(toggle)
  const input = screen.getByLabelText('Message') as HTMLTextAreaElement
  expect(document.activeElement).toBe(input)
  await user.type(input, 'Describe this check')
  await user.keyboard('{Escape}')
  await waitFor(() => expect(document.activeElement).toBe(toggle))
  expect(screen.queryByRole('complementary')).toBeNull()
  rerender(<Workspace {...props} theme={themes[3]} />)
  expect(main.scrollTop).toBe(124)
  rerender(<Workspace {...props} section="profile" />)
  expect(screen.queryByRole('button', { name: 'Coordinator' })).toBeNull()
  rerender(<Workspace {...props} theme={themes[3]} />)
  await user.click(screen.getByRole('button', { name: 'Coordinator' }))
  expect(screen.getByLabelText('Message')).toBe(input)
  expect(input.value).toBe('Describe this check')
  expect(screen.getByDisplayValue('Draft case')).toBeTruthy()
})

test('on narrow screens both panels prevent background interaction and release focus', async () => {
  const { user, props, rerender } = setup(true)
  const main = screen.getByRole('main')
  const navigation = screen.getByRole('button', { name: 'Open navigation' })
  await user.click(navigation)
  expect(main.closest('[inert]')).toBeTruthy()
  expect(screen.getByRole('dialog', { name: 'Navigation' })).toBeTruthy()
  await user.keyboard('{Escape}')
  await waitFor(() => expect(document.activeElement).toBe(navigation))
  await user.click(screen.getByRole('button', { name: 'Coordinator' }))
  expect(screen.getByRole('dialog', { name: 'Coordinator' })).toBeTruthy()
  expect(main.closest('[inert]')).toBeTruthy()
  rerender(<Workspace {...props} params={{ case_id: 'B' }} />)
  expect(screen.queryByRole('dialog')).toBeNull()
  expect(main.closest('[inert]')).toBeNull()
})
