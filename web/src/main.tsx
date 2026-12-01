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
  // The session first; the translations and the first page's code load
  // beside it (in development and test builds, once the mock API answers:
  // before it, a request would reach no one, and the router would see the
  // mock's address). The session's request goes out before the downloads
  // are parsed.
  await devExtras.startMockApi()
  startFirstScreen(client)
  await new Promise((resolve) => window.setTimeout(resolve, 0))
  const language = switchLanguage(initialLanguage())
  const router = createRouter()
  await language
  createRoot(root).render(
    <StrictMode>
      <App client={client} router={router} />
    </StrictMode>,
  )
}

void main()
