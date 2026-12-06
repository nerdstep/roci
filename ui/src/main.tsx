import { startColorScheme } from '@nerdstep/medina/lib/color-scheme'
import { setTheme } from '@tauri-apps/api/app'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'

import { App } from './App'
import { TooltipProvider } from './components/ui/tooltip'

import './styles.css'

// The Theme setting, before the first render. The title bar follows it too.
startColorScheme((scheme) => void setTheme(scheme === 'system' ? null : scheme))

createRoot(document.getElementById('app')!).render(
  <StrictMode>
    <TooltipProvider>
      <App />
    </TooltipProvider>
  </StrictMode>,
)
