import { useTranslation } from 'react-i18next'
import { Navigate } from 'react-router'

import { paths } from '@/app/paths'
import { NotificationPanel } from '@/components/shell/notification-center'
import { usePageTitle } from '@/components/shell/page-title'
import { useIsDesktop } from '@/lib/hooks'

/**
 * The notification centre as a page of its own, reached from the avatar's
 * panel on phones. Desktops open it from the bell instead.
 */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  usePageTitle(t('Notifications'))
  if (desktop) return <Navigate to={paths.timeline} replace />
  return (
    <div className="flex min-h-[70dvh] flex-col px-1">
      <NotificationPanel onNavigate={() => undefined} asPage />
    </div>
  )
}
