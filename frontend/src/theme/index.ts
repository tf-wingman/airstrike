// The same sRGB values drive the preview swatches and the live workspace.
export const themes = [
  {
    id: 'material-light', name: 'Material Light',
    canvas: '#FFFFFF', panel: '#F5F5F5', text: '#212121', panelText: '#212121',
    selected: '#E3F2FD', selectedText: '#0D47A1', primary: '#1565C0', onPrimary: '#FFFFFF',
    pass: '#2E7D32', fail: '#C62828', border: '#757575', muted: '#616161', panelMuted: '#616161',
  },
  {
    id: 'material-dark', name: 'Material Dark',
    canvas: '#121212', panel: '#212121', text: '#FAFAFA', panelText: '#FAFAFA',
    selected: '#0D47A1', selectedText: '#E3F2FD', primary: '#90CAF9', onPrimary: '#121212',
    pass: '#81C784', fail: '#EF9A9A', border: '#9E9E9E', muted: '#BDBDBD', panelMuted: '#BDBDBD',
  },
  {
    id: 'monokai-light', name: 'Monokai Light',
    canvas: '#FAFAFA', panel: '#E6E3C3', text: '#49483E', panelText: '#49483E',
    selected: '#CCC9AD', selectedText: '#49483E', primary: '#684D99', onPrimary: '#FAFAFA',
    pass: '#0089B3', fail: '#F9005A', border: '#797765', muted: '#5E5B4F', panelMuted: '#5E5B4F',
  },
  {
    id: 'monokai-dark', name: 'Monokai Dark',
    canvas: '#272822', panel: '#1E1F1C', text: '#F8F8F2', panelText: '#F8F8F2',
    selected: '#414339', selectedText: '#F8F8F2', primary: '#66D9EF', onPrimary: '#272822',
    pass: '#A6E22E', fail: '#F92672', border: '#88887A', muted: '#BFBFAC', panelMuted: '#BFBFAC',
  },
  {
    id: 'solarized-light', name: 'Solarized Light',
    canvas: '#FDF6E3', panel: '#EEE8D5', text: '#586E75', panelText: '#073642',
    selected: '#073642', selectedText: '#FDF6E3', primary: '#073642', onPrimary: '#FDF6E3',
    pass: '#6C71C4', fail: '#DC322F', border: '#657B83', muted: '#586E75', panelMuted: '#073642',
  },
  {
    id: 'solarized-dark', name: 'Solarized Dark',
    canvas: '#002B36', panel: '#073642', text: '#839496', panelText: '#93A1A1',
    selected: '#93A1A1', selectedText: '#002B36', primary: '#93A1A1', onPrimary: '#002B36',
    pass: '#859900', fail: '#93A1A1', border: '#839496', muted: '#839496', panelMuted: '#93A1A1',
  },
] as const

export type Theme = (typeof themes)[number]
export type ThemeId = Theme['id']

export function findTheme(id?: string): Theme {
  return themes.find(theme => theme.id === id) ?? themes[0]
}

export function applyTheme(theme: Theme, root = document.documentElement) {
  root.dataset.theme = theme.id
  root.style.colorScheme = theme.id.endsWith('-dark') ? 'dark' : 'light'
  for (const [key, value] of Object.entries(theme)) {
    if (key === 'id' || key === 'name') continue
    const token = key.replace(/[A-Z]/g, letter => '-' + letter.toLowerCase())
    root.style.setProperty('--' + token, value)
  }
}
