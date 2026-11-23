import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'

import '@/styles/index.css'
import { devExtras } from '@/dev/extras'

async function main() {
  await devExtras.startMockApi()
  const root = document.getElementById('root')
  if (!root) throw new Error('missing #root')
  createRoot(root).render(
    <StrictMode>
      <p className="p-8 text-xl">Vault for iCloud</p>
    </StrictMode>,
  )
}

void main()
