import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'

import '@/styles/index.css'
import { initialLanguage, switchLanguage } from '@/i18n'
import { createQueryClient } from '@/api/queries'
import { App } from '@/app/app'
import { startFirstScreen } from '@/app/first-screen'
import { createRouter } from '@/app/router'
import { devExtras } from '@/dev/extras'
import { sweepEpoch } from '@/lib/sweep'

// The boot frame (index.html) is on screen: its light keeps its clock from here on.
sweepEpoch()

async function main() {
  const root = document.getElementById('root')
  if (!root) throw new Error('missing #root')
  const client = createQueryClient()
  // The translations, the session and the first page's code load side by side.
  const language = switchLanguage(initialLanguage())
  await devExtras.startMockApi()
  const router = createRouter()
  startFirstScreen(client)
  await language
  createRoot(root).render(
    <StrictMode>
      <App client={client} router={router} />
    </StrictMode>,
  )
}

void main()
