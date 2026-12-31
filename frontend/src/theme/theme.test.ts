// @vitest-environment jsdom
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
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
    for (const [role, color] of Object.entries(theme.syntax ?? {})) {
      expect(contrast(surface, color), role).toBeGreaterThanOrEqual(role === 'heading' ? 3 : 4.5)
    }
    for (const control of [theme.border, theme.pass, theme.fail]) {
      expect(contrast(surface, control)).toBeGreaterThanOrEqual(3)
    }
  }
})

test('Monokai distinguishes labels, strings, actions, types and numbers and clears them on exit', () => {
  const root = document.createElement('div')
  applyTheme(findTheme('monokai-dark'), root)
  expect(root.style.getPropertyValue('--syntax-heading')).toBe('#F92672')
  expect(root.style.getPropertyValue('--syntax-string')).toBe('#E6DB74')
  expect(root.style.getPropertyValue('--syntax-function')).toBe('#A6E22E')
  expect(root.style.getPropertyValue('--syntax-type')).toBe('#66D9EF')
  expect(root.style.getPropertyValue('--syntax-number')).toBe('#AE81FF')
  applyTheme(findTheme('monokai-light'), root)
  expect(root.style.getPropertyValue('--syntax-heading')).toBe('#F9005A')
  expect(root.style.getPropertyValue('--syntax-number')).toBe('#684D99')
  expect(root.style.getPropertyValue('--primary')).not.toBe('#684D99')
  applyTheme(findTheme('material-light'), root)
  expect(root.style.cssText).not.toContain('--syntax-')
})

test.each(['solarized-light', 'solarized-dark'])('%s keeps independent accent roles', id => {
  const theme = findTheme(id)
  const root = document.createElement('div')
  applyTheme(theme, root)
  const colors = ['keyword', 'function', 'string', 'type', 'constant', 'number', 'parameter']
    .map(role => root.style.getPropertyValue('--syntax-' + role))
  expect(colors).not.toContain('')
  expect(new Set([...colors, theme.fail]).size).toBe(8)
  expect(colors[0]).toBe(id === 'solarized-dark' ? '#FF7D44' : '#A73D12')
  expect(colors[1]).toBe(theme.primary)
})

test('offline reports use the workspace colors for each theme', () => {
  const sheet = new CSSStyleSheet()
  sheet.replaceSync(readFileSync(resolve(import.meta.dirname, '../../../backend/report/src/report.css'), 'utf8'))
  const root = document.createElement('div')
  for (const theme of themes) {
    applyTheme(theme, root)
    const selector = theme.id === 'material-light' ? ':root' : `[data-theme="${theme.id}"]`
    const rule = Array.from(sheet.cssRules).find(r => r instanceof CSSStyleRule && r.selectorText === selector)
    if (!(rule instanceof CSSStyleRule)) throw new Error('Missing report theme ' + theme.id)
    for (const key of Array.from(rule.style)) {
      expect(rule.style.getPropertyValue(key).trim(), theme.id + ' ' + key).toBe(root.style.getPropertyValue(key))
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
