/**
 * The one empty state of a page about the photos when there are none yet:
 * no iCloud account linked, or nothing synced yet. Pages show it instead of
 * a stack of empty sections.
 */
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { IdCardIcon, SyncIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { EmptyState } from '@/components/ui/states'
import { cn } from '@/lib/utils'

export function LibraryEmpty({
  noAccounts,
  className,
}: {
  /** No account the user sees, as opposed to accounts that brought nothing yet. */
  noAccounts: boolean
  className?: string
}) {
  const { t } = useTranslation()
  return noAccounts ? (
    <EmptyState
      as="h2"
      icon={<IdCardIcon />}
      title={t('No iCloud account linked yet')}
      className={cn('py-12', className)}
      action={
        <Button asChild size="sm" variant="primary">
          <Link to="/link">{t('Link an iCloud account')}</Link>
        </Button>
      }
    >
      {t('Once linked, photos start syncing to this host.')}
    </EmptyState>
  ) : (
    <EmptyState
      as="h2"
      icon={<SyncIcon />}
      title={t('Nothing synced yet')}
      className={cn('py-12', className)}
    >
      {t('Photos appear here as soon as the first sync brings them in.')}
    </EmptyState>
  )
}
