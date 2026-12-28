// @vitest-environment jsdom
import { cleanup, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, expect, it } from 'vitest'
import { Appearance, ThemeButton } from './appearance'

afterEach(() => {
  cleanup()
  localStorage.clear()
})

it('changes the palette without remounting the workspace or losing draft text', async () => {
  const user = userEvent.setup()
  render(
    <Appearance>
      <input placeholder="Draft" />
      <ThemeButton compact />
    </Appearance>,
  )
  const draft = screen.getByPlaceholderText('Draft')
  await user.type(draft, 'Keep this')
  await user.click(screen.getByRole('button', { name: 'Appearance' }))
  await user.click(screen.getByRole('button', { name: 'Monokai Dark' }))
  expect(document.documentElement.dataset.theme).toBe('monokai-dark')
  await user.click(screen.getByRole('button', { name: 'Close' }))
  expect(screen.getByDisplayValue('Keep this')).toBe(draft)
})
