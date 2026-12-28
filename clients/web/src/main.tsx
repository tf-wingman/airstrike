import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './ui/base.css'
import { selectedTheme } from './ui/theme'
import { App } from './app'

document.documentElement.dataset.theme = selectedTheme()
createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
)
