/**
 * The words that say whose a shared album is, and who added its items. The
 * pages never say "you": an administrator may be looking at someone else's
 * account, so the account's name is used.
 */
import type { TFunction } from 'i18next'

import type { AccountSummary } from '@/api/types'
import { joinNames } from '@/i18n/labels'

/** The route of a shared album (any copy's id opens it). */
export function sharedAlbumHref(id: string): string {
  return `/albums/shared-albums/${encodeURIComponent(id)}`
}

/**
 * Where an album comes from, for its card: "From Shufen Zhang", "Shared by
 * someone else" (no name), or "Shared from this account"; "…, not shared
 * now" while no copy is.
 */
export function albumFrom(
  t: TFunction,
  album: { owned: boolean; ownerName: string | null; notSharedSince: string | null },
): string {
  const from = album.owned
    ? t('Shared from this account')
    : album.ownerName
      ? t('From {accounts}', { accounts: album.ownerName })
      : t('Shared by someone else')
  return album.notSharedSince ? t('{from}, not shared now', { from }) : from
}

/** A person who added items: the name, the account's own name, or "Someone else". */
export function addedByName(
  t: TFunction,
  addedBy: string | null,
  byAccount: boolean,
  account: AccountSummary | undefined,
): string {
  if (byAccount && account) return account.name
  return addedBy ?? t('Someone else')
}

/** The accounts' names, the language's way ("Ming's iCloud and Meiling's iCloud"). */
export function accountNames(language: string, accounts: readonly AccountSummary[]): string {
  return joinNames(
    language,
    accounts.map((a) => a.name),
  )
}
