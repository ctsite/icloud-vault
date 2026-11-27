import { QueryClientProvider } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { RouterProvider } from 'react-router/dom'

import { createRouter } from './router'

import { createQueryClient } from '@/api/queries'
import { Toaster } from '@/components/ui/toast'
import { TooltipProvider } from '@/components/ui/tooltip'

export function App() {
  const { t } = useTranslation()
  const [client] = useState(createQueryClient)
  const [router] = useState(createRouter)
  return (
    <QueryClientProvider client={client}>
      <TooltipProvider delayDuration={400}>
        <RouterProvider router={router} />
        <Toaster
          label={t('Status messages')}
          regionLabel={t('Status messages ({key})', { key: 'F8' })}
        />
      </TooltipProvider>
    </QueryClientProvider>
  )
}
