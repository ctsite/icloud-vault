import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'

import '@/styles/index.css'
import { initialLanguage, switchLanguage } from '@/i18n'
import { App } from '@/app/app'
import { devExtras } from '@/dev/extras'

async function main() {
  await Promise.all([devExtras.startMockApi(), switchLanguage(initialLanguage())])
  const root = document.getElementById('root')
  if (!root) throw new Error('missing #root')
  createRoot(root).render(
    <StrictMode>
      <App />
    </StrictMode>,
  )
}

void main()
