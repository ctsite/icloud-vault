import { QueryClientProvider, type QueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { RouterProvider } from 'react-router/dom'

import { createRouter } from './router'

import { createQueryClient } from '@/api/queries'
import { Toaster } from '@/components/ui/toast'
import { TooltipProvider } from '@/components/ui/tooltip'

/**
 * The website. main.tsx passes the query client and the router it made
 * before rendering (the session and the first page's code are on their way
 * by then); tests let the app make its own.
 */
export function App(props: { client?: QueryClient; router?: ReturnType<typeof createRouter> }) {
  const { t } = useTranslation()
  const [client] = useState(() => props.client ?? createQueryClient())
  const [router] = useState(() => props.router ?? createRouter())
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
