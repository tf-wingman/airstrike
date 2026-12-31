// @vitest-environment jsdom
import { expect, test } from 'vitest'
import { applyTheme, findTheme, themes } from './index'

function luminance(hex: string) {
  const [r, g, b] = [1, 3, 5].map(i => {
    const channel = parseInt(hex.slice(i, i + 2), 16) / 255
    return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4
  })
  return r * 0.2126 + g * 0.7152 + b * 0.0722
}

function contrast(a: string, b: string) {
  const values = [luminance(a), luminance(b)]
  return (Math.max(...values) + 0.05) / (Math.min(...values) + 0.05)
}

test.each([
  ['material-light', '#1565C0', '#FFFFFF', '#F5F5F5'],
  ['material-dark', '#90CAF9', '#121212', '#212121'],
])('%s uses Material blue on neutral surfaces', (id, primary, canvas, panel) => {
  expect(findTheme(id)).toMatchObject({ id, primary, canvas, panel })
})

test.each(themes)('$name keeps text, icons and controls legible', theme => {
  expect(contrast(theme.primary, theme.onPrimary)).toBeGreaterThanOrEqual(4.5)
  expect(contrast(theme.selected, theme.selectedText)).toBeGreaterThanOrEqual(4.5)
  for (const [surface, text, muted] of [
    [theme.canvas, theme.text, theme.muted],
    [theme.panel, theme.panelText, theme.panelMuted],
  ]) {
    expect(contrast(surface, text)).toBeGreaterThanOrEqual(4.5)
    expect(contrast(surface, muted)).toBeGreaterThanOrEqual(4.5)
    expect(contrast(surface, theme.primary)).toBeGreaterThanOrEqual(4.5)
    for (const control of [theme.border, theme.pass, theme.fail]) {
      expect(contrast(surface, control)).toBeGreaterThanOrEqual(3)
    }
  }
})

test('the six profile choices apply the same colors as their previews', () => {
  const root = document.createElement('div')
  expect(themes).toHaveLength(6)
  for (const theme of themes) {
    applyTheme(findTheme(theme.id), root)
    expect(root.dataset.theme).toBe(theme.id)
    expect(root.style.getPropertyValue('--canvas')).toBe(theme.canvas)
    expect(root.style.getPropertyValue('--panel-text')).toBe(theme.panelText)
    expect(root.style.getPropertyValue('--selected-text')).toBe(theme.selectedText)
    expect(root.style.getPropertyValue('--on-primary')).toBe(theme.onPrimary)
  }
  expect(findTheme('unknown').id).toBe('material-light')
})
