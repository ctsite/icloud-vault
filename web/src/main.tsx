import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'

import '@/styles/index.css'
import { initialLanguage, switchLanguage } from '@/i18n'
import { App } from '@/app/app'
import { devExtras } from '@/dev/extras'
import { sweepEpoch } from '@/lib/sweep'

// The boot frame (index.html) is on screen: its light keeps its clock from here on.
sweepEpoch()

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
