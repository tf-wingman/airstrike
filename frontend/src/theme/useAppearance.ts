import { useLayoutEffect, useRef, useState } from 'react'
import { api, message, useResource } from '../api'
import type { Profile } from '../types'
import { applyTheme, findTheme, type ThemeId } from './index'

export function useAppearance() {
  const profile = useResource<Profile>('/api/profile')
  const [choice, setChoice] = useState<ThemeId>()
  const [error, setError] = useState('')
  const saves = useRef(Promise.resolve())
  const theme = findTheme(choice ?? profile.data?.theme)
  useLayoutEffect(() => applyTheme(theme), [theme])

  function setTheme(id: ThemeId) {
    setChoice(id)
    setError('')
    // Apply the palette immediately and serialize writes so rapid choices stay in order.
    saves.current = saves.current.then(async () => {
      try {
        await api.patch<Profile>('/api/profile', { theme: id })
        setError('')
      } catch (reason) {
        setError('Theme not saved. ' + message(reason))
      }
    })
  }

  return { theme, setTheme, error, profile }
}
