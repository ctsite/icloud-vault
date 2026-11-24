import type { TFunction } from 'i18next'

import type { UserSummary } from '@/api/types'

/** An iCloud account owner's name, or "No owner" for an account without one. */
export function ownerName(t: TFunction, owner: UserSummary | null): string {
  return owner?.displayName ?? t('No owner')
}
