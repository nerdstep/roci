import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'

import { Services } from './components/Services'

import './styles.css'

createRoot(document.getElementById('app')!).render(
  <StrictMode>
    <Services />
  </StrictMode>,
)
