/**
 * The timeline's account filter: which accounts it offers (those whose
 * photos the user sees: own, shared with them, or every one for the super
 * administrator; a disabled account's photos stay in the vault), and the
 * list a choice names. An address naming an account the user doesn't see
 * shows them all.
 */
import type { AccountSummary } from '@/api/types'
import { listSource, type ListSource } from '@/features/library/list-source'

/** The accounts the filter offers. */
export function filterAccounts(accounts: readonly AccountSummary[]): AccountSummary[] {
  return accounts.filter((account) => account.access !== 'none')
}

/** The account an address asks for, if the user sees it. */
export function chosenAccount(
  accounts: readonly AccountSummary[],
  asked: string | null,
): AccountSummary | null {
  return filterAccounts(accounts).find((account) => account.id === asked) ?? null
}

/** The timeline's list: every account the user sees, or the one chosen (by id). */
export function timelineSource(chosen: string | null | undefined): ListSource {
  return listSource({ accounts: chosen ? [chosen] : [] })
}
