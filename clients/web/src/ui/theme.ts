import { useEffect, useLayoutEffect, useState } from 'react'

export const themes = {
  'material-light': 'Material Light',
  'material-dark': 'Material Dark',
  'monokai-light': 'Monokai Light',
  'monokai-dark': 'Monokai Dark',
  'solarized-light': 'Solarized Light',
  'solarized-dark': 'Solarized Dark',
} as const

export type Theme = keyof typeof themes

const preference = 'airstrike.theme'
const fallback = 'material-light'

export function selectedTheme(): Theme {
  try {
    const value = localStorage.getItem(preference)
    if (value && Object.hasOwn(themes, value)) return value as Theme
  } catch {
    // The app also works in browsers with storage disabled.
  }
  return fallback
}

export function useTheme() {
  const [theme, setCurrent] = useState(selectedTheme)
  useEffect(() => {
    const sync = (event: StorageEvent) => {
      if (event.key === preference || !event.key) setCurrent(selectedTheme())
    }
    window.addEventListener('storage', sync)
    return () => window.removeEventListener('storage', sync)
  }, [])
  useLayoutEffect(() => {
    const root = document.documentElement
    if (root.dataset.theme === theme) return
    // Keep text and background in the same palette even on controls that
    // normally animate on hover. Commit the new colors before restoring motion.
    root.dataset.switchingTheme = ''
    root.dataset.theme = theme
    void root.offsetHeight
    delete root.dataset.switchingTheme
  }, [theme])
  function setTheme(value: Theme) {
    setCurrent(value)
    try {
      localStorage.setItem(preference, value)
    } catch {
      // Retain the in-memory preference until the tab closes.
    }
  }
  return { theme, setTheme }
}
