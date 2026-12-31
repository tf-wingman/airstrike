import { themes, type ThemeId } from '../theme'
import './themes.css'

interface ThemeSelectorProps {
  theme: ThemeId
  setTheme: (theme: ThemeId) => void
}

export function ThemeSelector({ theme, setTheme }: ThemeSelectorProps) {
  return (
    <section aria-labelledby="appearance" className="stack">
      <h2 id="appearance">Appearance</h2>
      <div className="profile-themes" role="radiogroup" aria-label="Theme">
        {themes.map(palette => (
          <label key={palette.id}>
            <input
              type="radio"
              name="theme"
              checked={theme === palette.id}
              onChange={() => setTheme(palette.id)}
            />
            <svg aria-hidden="true" viewBox="0 0 84 44" width="84" height="44">
              <rect width="84" height="44" fill={palette.canvas} />
              <rect width="26" height="44" fill={palette.panel} />
              <path d="M5 9h14 M5 28h12 M5 35h14" stroke={palette.panelText} strokeWidth="2" />
              <rect x="2" y="14" width="22" height="9" rx="2" fill={palette.selected} />
              <path d="M5 18.5h14" stroke={palette.selectedText} strokeWidth="2" />
              <path d="M33 10h21" stroke={palette.syntax?.heading ?? palette.text} strokeWidth="4" />
              <path d="M33 18h43" stroke={palette.syntax?.string ?? palette.text} strokeWidth="2" />
              <path d="M33 23h36" stroke={palette.text} strokeWidth="2" />
              <rect x="33" y="29" width="24" height="9" rx="2" fill={palette.primary} />
              <path d="M38 33.5h14" stroke={palette.onPrimary} strokeWidth="2" />
            </svg>
            {palette.name}
          </label>
        ))}
      </div>
    </section>
  )
}
