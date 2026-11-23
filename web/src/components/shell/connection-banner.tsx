/**
 * Says plainly when the site cannot reach the service: the device is
 * offline, or the service does not answer (restarting, the network
 * dropped). There is no offline mode, so nothing pretends to work; while the
 * service is away it is asked again every few seconds, and everything shown
 * reloads once it answers.
 */
import { useQueryClient } from '@tanstack/react-query'
import { useEffect, useSyncExternalStore } from 'react'
import { useTranslation } from 'react-i18next'

import { api, isReachable, onReachability } from '@/api/client'
import { AlertCircleIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'

function subscribeOnline(listener: () => void): () => void {
  window.addEventListener('online', listener)
  window.addEventListener('offline', listener)
  return () => {
    window.removeEventListener('online', listener)
    window.removeEventListener('offline', listener)
  }
}

const retryMs = 5_000

export function ConnectionBanner() {
  const { t } = useTranslation()
  const client = useQueryClient()
  const online = useSyncExternalStore(subscribeOnline, () => navigator.onLine)
  const reachable = useSyncExternalStore(onReachability, isReachable)
  const away = !online || !reachable

  // While the service is away, ask again now and then.
  useEffect(() => {
    if (!online || reachable) return
    const timer = window.setInterval(() => void api.session.get().catch(() => undefined), retryMs)
    return () => window.clearInterval(timer)
  }, [online, reachable])

  // Back: reload what is shown.
  useEffect(() => {
    if (away) return
    return onReachability(() => {
      if (isReachable()) void client.invalidateQueries()
    })
  }, [away, client])
  useEffect(() => {
    const back = () => void client.invalidateQueries()
    window.addEventListener('online', back)
    return () => window.removeEventListener('online', back)
  }, [client])

  return (
    <div role="status" aria-live="polite" className="sticky top-0 z-30">
      {away ? (
        <Alert tone="warn" icon={<AlertCircleIcon />} className="m-3 md:mx-6">
          <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-4 gap-y-2">
            <div className="min-w-0 flex-1">
              <p className="font-medium">
                {online ? t("Can't reach Vault for iCloud") : t("You're offline")}
              </p>
              <p className="text-muted-foreground">
                {online
                  ? t('Trying again by itself; what is shown may be out of date.')
                  : t(
                      'Vault for iCloud needs a connection to the NAS and keeps nothing for offline use. It goes on when the connection is back.',
                    )}
              </p>
            </div>
            {online ? (
              <Button
                size="sm"
                variant="secondary"
                onClick={() => void api.session.get().catch(() => undefined)}
              >
                {t('Try again')}
              </Button>
            ) : null}
          </div>
        </Alert>
      ) : null}
    </div>
  )
}
