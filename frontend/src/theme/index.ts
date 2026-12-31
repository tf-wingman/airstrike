// The same sRGB values drive the preview swatches and the live workspace.
export const themes = [
  {
    id: 'material-light', name: 'Material Light',
    canvas: '#FEF7FF', panel: '#F3EDF7', text: '#1D1B20', panelText: '#1D1B20',
    selected: '#EADDFF', selectedText: '#21005D', primary: '#6750A4', onPrimary: '#FFFFFF',
    pass: '#625B71', fail: '#B3261E', border: '#79747E', muted: '#625B71', panelMuted: '#625B71',
  },
  {
    id: 'material-dark', name: 'Material Dark',
    canvas: '#141218', panel: '#211F26', text: '#E6E0E9', panelText: '#E6E0E9',
    selected: '#4F378B', selectedText: '#EADDFF', primary: '#D0BCFF', onPrimary: '#381E72',
    pass: '#CCC2DC', fail: '#F2B8B5', border: '#938F99', muted: '#C5BDCE', panelMuted: '#C5BDCE',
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
