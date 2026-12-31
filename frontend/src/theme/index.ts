// Keep the original pink for large headings. Small keywords need more contrast.
const monokaiLight = {
  heading: '#F9005A', keyword: '#C30046', string: '#6E671F', function: '#456A00',
  type: '#006A8A', parameter: '#904D00', number: '#684D99', constant: '#684D99',
}
const monokaiDark = {
  heading: '#F92672', keyword: '#FF5A94', string: '#E6DB74', function: '#A6E22E',
  type: '#66D9EF', parameter: '#FD971F', number: '#AE81FF', constant: '#AE81FF',
}

// Solarized uses orange for imports, blue for functions, teal for strings
// and yellow for constants. Adjust small text for each background.
const solarizedLight = {
  heading: '#CB4B16', keyword: '#A73D12', string: '#17665F', function: '#116399',
  type: '#596600', parameter: '#50559A', number: '#AB2268', constant: '#795B00',
}
const solarizedDark = {
  heading: '#D45520', keyword: '#FF7D44', string: '#36B7AD', function: '#52AFF0',
  type: '#9BB500', parameter: '#A2A5F4', number: '#FF68AD', constant: '#D1A118',
}
const syntaxRoles = ['heading', 'keyword', 'string', 'function', 'type', 'parameter', 'number', 'constant'] as const

// The same sRGB values drive the preview swatches and the live workspace.
export const themes = [
  {
    id: 'material-light', name: 'Material Light', syntax: null,
    canvas: '#FFFFFF', panel: '#F5F5F5', text: '#212121', panelText: '#212121',
    selected: '#E3F2FD', selectedText: '#0D47A1', primary: '#1565C0', onPrimary: '#FFFFFF',
    pass: '#2E7D32', fail: '#C62828', border: '#757575', muted: '#616161', panelMuted: '#616161',
  },
  {
    id: 'material-dark', name: 'Material Dark', syntax: null,
    canvas: '#121212', panel: '#212121', text: '#FAFAFA', panelText: '#FAFAFA',
    selected: '#0D47A1', selectedText: '#E3F2FD', primary: '#90CAF9', onPrimary: '#121212',
    pass: '#81C784', fail: '#EF9A9A', border: '#9E9E9E', muted: '#BDBDBD', panelMuted: '#BDBDBD',
  },
  {
    id: 'monokai-light', name: 'Monokai Light', syntax: monokaiLight,
    canvas: '#FAFAFA', panel: '#F4F3EC', text: '#49483E', panelText: '#49483E',
    selected: '#CCC9AD', selectedText: '#49483E', primary: monokaiLight.function, onPrimary: '#FAFAFA',
    pass: '#558100', fail: '#F9005A', border: '#75715E', muted: '#5E5B4F', panelMuted: '#5E5B4F',
  },
  {
    id: 'monokai-dark', name: 'Monokai Dark', syntax: monokaiDark,
    canvas: '#272822', panel: '#1E1F1C', text: '#F8F8F2', panelText: '#F8F8F2',
    selected: '#414339', selectedText: '#F8F8F2', primary: monokaiDark.function, onPrimary: '#272822',
    pass: '#A6E22E', fail: '#F92672', border: '#99947C', muted: '#C2C2BF', panelMuted: '#C2C2BF',
  },
  {
    id: 'solarized-light', name: 'Solarized Light', syntax: solarizedLight,
    canvas: '#FDF6E3', panel: '#EEE8D5', text: '#586E75', panelText: '#073642',
    selected: '#073642', selectedText: '#FDF6E3', primary: solarizedLight.function, onPrimary: '#FDF6E3',
    pass: '#596600', fail: '#DC322F', border: '#657B83', muted: '#586E75', panelMuted: '#073642',
  },
  {
    id: 'solarized-dark', name: 'Solarized Dark', syntax: solarizedDark,
    canvas: '#002B36', panel: '#073642', text: '#839496', panelText: '#93A1A1',
    selected: '#93A1A1', selectedText: '#002B36', primary: solarizedDark.function, onPrimary: '#002B36',
    pass: '#859900', fail: '#F15C57', border: '#839496', muted: '#839496', panelMuted: '#93A1A1',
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
    if (key === 'id' || key === 'name' || typeof value !== 'string') continue
    const token = key.replace(/[A-Z]/g, letter => '-' + letter.toLowerCase())
    root.style.setProperty('--' + token, value)
  }
  for (const role of syntaxRoles) {
    root.style.setProperty('--syntax-' + role, theme.syntax?.[role] ?? '')
  }
}
