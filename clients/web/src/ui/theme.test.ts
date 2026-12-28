// @vitest-environment jsdom
import { act, cleanup, renderHook } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { selectedTheme, themes, useTheme, type Theme } from './theme'
import { readFileSync } from 'node:fs'

const palette = readFileSync('src/ui/themes.css', 'utf8')

afterEach(() => {
  cleanup()
  vi.restoreAllMocks()
  localStorage.clear()
})

it('selects all six palettes immediately and remembers them across sessions', () => {
  const hook = renderHook(useTheme)
  expect(Object.keys(themes)).toHaveLength(6)
  for (const theme of Object.keys(themes) as Theme[]) {
    act(() => hook.result.current.setTheme(theme))
    expect(document.documentElement.dataset.theme).toBe(theme)
    expect(selectedTheme()).toBe(theme)
    expect(palette).toContain(`[data-theme='${theme}']`)
  }
})

it('ignores unrecognized preferences and tolerates disabled storage', () => {
  localStorage.setItem('airstrike.theme', '__proto__')
  expect(selectedTheme()).toBe('material-light')
  vi.spyOn(window, 'localStorage', 'get').mockImplementation(() => {
    throw new DOMException('Disabled')
  })
  const hook = renderHook(useTheme)
  act(() => hook.result.current.setTheme('solarized-dark'))
  expect(hook.result.current.theme).toBe('solarized-dark')
})
