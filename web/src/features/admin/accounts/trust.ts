import { useTranslation } from 'react-i18next'

import { daysUntil, formatInDays } from './format'

import type { AccountStatus } from '@/api/types'

/** Apple's trust is said to run out soon within this many days (owners are told a week ahead). */
export const trustWarningDays = 7

export interface TrustState {
  /** "in 38 days", "Expired", or null when unknown. */
  text: string | null
  /** Expired, or running out within a week. */
  warn: boolean
  days: number | null
}

/** When Apple's trust for an account runs out, as a countdown in days. */
export function useTrust(status: AccountStatus, trustExpiresAt: string | null): TrustState {
  const { t } = useTranslation()
  if (status === 'needs_reauth')
    return { text: t('Expired', { context: 'trust' }), warn: true, days: null }
  if (!trustExpiresAt || status === 'disabled') return { text: null, warn: false, days: null }
  const days = daysUntil(trustExpiresAt)
  if (days < 0) return { text: t('Expired', { context: 'trust' }), warn: true, days }
  return { text: formatInDays(days), warn: days <= trustWarningDays, days }
}
