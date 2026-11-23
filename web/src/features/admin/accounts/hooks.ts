/** Hooks for the account pages' words that depend on more than one value. */
import { useTranslation } from 'react-i18next'

import { formatComing } from './format'

import type { AccountDetail } from '@/api/types'

/** When the next run is, or why there is none. */
export function useNextRunText(account: AccountDetail): string {
  const { t } = useTranslation()
  if (account.status === 'disabled') return t('Not scheduled')
  if (account.status === 'needs_reauth') return t('After signing in again')
  if (account.status === 'error') return t('Paused after repeated failures')
  if (account.schedule.enabled && account.nextRunAt) return formatComing(account.nextRunAt)
  if (account.sync) return t('After this sync')
  return t('Not scheduled')
}

/** The mirror mode's line: "Mirror, deleted here 7 days after iCloud". */
export function useMirrorText(days: number): string {
  const { t } = useTranslation()
  return days === 0
    ? t('Mirror, deleted here as soon as in iCloud')
    : t('Mirror, deleted here {count} days after iCloud', {
        count: days,
        defaultValue_one: 'Mirror, deleted here {count} day after iCloud',
      })
}
