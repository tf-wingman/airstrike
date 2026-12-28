import { createContext, useContext, useState, type ReactNode } from 'react'
import { Check, Palette } from 'lucide-react'
import { Button, Dialog, IconButton } from '../ui'
import { themes, useTheme, type Theme } from '../ui/theme'
import mark from '../../../../assets/airstrike.svg?raw'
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

const svg = (value: string) => 'data:image/svg+xml,' + encodeURIComponent(value)
const lightMark = svg(mark)
export const darkMark = svg(
  mark
    .replaceAll('#fcf7eb', '#0d2141')
    .replaceAll('#10264a', '#fcf7eb')
    .replaceAll('#203f6d', '#cad5e7'),
)
export function Brand() {
  return (
    <span className="brand">
      <img src={lightMark} alt="" width="30" height="30" />
      <img src={darkMark} alt="" width="30" height="30" />
      AirStrike
    </span>
  )
}
