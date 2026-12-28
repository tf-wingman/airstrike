import { createContext, useContext, useState, type ReactNode } from 'react'
import { Check, Palette } from 'lucide-react'
import { Button, Dialog, IconButton } from '../ui'
import { themes, useTheme, type Theme } from '../ui/theme'
import './appearance.css'

const ThemeDialog = createContext<(() => void) | null>(null)

export function ThemeButton({ compact }: { compact?: boolean }) {
  const show = useContext(ThemeDialog)
  if (!show) throw new Error('ThemeButton needs an Appearance provider.')
  return compact ? (
    <IconButton label="Appearance" icon={Palette} onClick={show} />
  ) : (
    <Button variant="quiet" icon={Palette} onClick={show}>
      Appearance
    </Button>
  )
}

export function Appearance({ children }: { children: ReactNode }) {
  const { theme, setTheme } = useTheme()
  const [open, setOpen] = useState(false)
  return (
    <ThemeDialog.Provider value={() => setOpen(true)}>
      {children}
      {open && (
        <Dialog title="Appearance" onClose={() => setOpen(false)}>
          <div className="theme-options">
            {(Object.keys(themes) as Theme[]).map((key) => (
              <button
                key={key}
                type="button"
                data-theme={key}
                aria-pressed={theme === key}
                onClick={() => setTheme(key)}
              >
                <span className="theme-preview" aria-hidden>
                  <span />
                  <span />
                  <span />
                </span>
                <span className="spread">
                  {themes[key]}
                  {theme === key && <Check size={16} aria-hidden />}
                </span>
              </button>
            ))}
          </div>
        </Dialog>
      )}
    </ThemeDialog.Provider>
  )
}

export function Brand() {
  return (
    <span className="brand">
      <svg aria-hidden viewBox="0 0 36 36" fill="currentColor" width="30" height="30">
        <path d="M34 2 23.6 33.4 15 23 27 9.4 12.2 19.8 1 15.7z" />
        <path d="m13.4 25 4.8 5.8-7 2.4z" opacity=".64" />
      </svg>
      AirStrike
    </span>
  )
}
