// @vitest-environment jsdom
import { render, screen } from '@testing-library/react'
import { userEvent } from '@testing-library/user-event'
import { expect, test, vi } from 'vitest'
import { themes } from '../theme'
import { ThemeSelector } from './ThemeSelector'

test('each theme shows the actual workspace colors and supports keyboard selection', async () => {
  const user = userEvent.setup()
  const setTheme = vi.fn()
  render(<ThemeSelector theme={themes[0].id} setTheme={setTheme} />)
  expect(screen.getAllByRole('radio')).toHaveLength(6)
  for (const palette of themes) {
    const choice = screen.getByRole('radio', { name: palette.name })
    const swatch = choice.closest('label')!.querySelector('svg')!
    const fills = Array.from(swatch.querySelectorAll('rect'), rect => rect.getAttribute('fill'))
    expect(fills).toEqual([palette.canvas, palette.panel, palette.selected, palette.primary])
    const strokes = Array.from(swatch.querySelectorAll('path'), path => path.getAttribute('stroke'))
    expect(strokes).toContain(palette.syntax?.heading ?? palette.text)
    expect(strokes).toContain(palette.syntax?.string ?? palette.text)
  }

  await user.tab()
  expect(document.activeElement).toBe(screen.getByRole('radio', { checked: true }))
  await user.keyboard('{ArrowRight}')
  expect(setTheme).toHaveBeenCalledWith(themes[1].id)
})
