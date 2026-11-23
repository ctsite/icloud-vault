import type { TFunction } from 'i18next'
import { markValue, resolveValueMarks, spacesBesideLatin } from './spacing'

import type { AccountStatus, Role } from '@/api/types'
import type { NavKey } from '@/components/shell/nav-config'

/*
 * Words chosen by a value. Each case is a literal call, so the extraction
 * check sees every English sentence the website can show.
 */

export function navLabel(t: TFunction, key: NavKey): string {
  switch (key) {
    case 'photos':
      return t('Photos')
    case 'albums':
      return t('Albums')
    case 'search':
      return t('Search')
    case 'me':
      return t('Me')
    case 'overview':
      return t('Overview')
    case 'accounts':
      return t('iCloud accounts')
    case 'users':
      return t('Users and access')
    case 'integrations':
      return t('Integrations')
    case 'system':
      return t('System settings')
    case 'audit':
      return t('Audit log')
    case 'about':
      return t('About and updates')
  }
}

export function roleLabel(t: TFunction, role: Role): string {
  switch (role) {
    case 'super_admin':
      return t('Super administrator')
    case 'admin':
      return t('Administrator')
    case 'user':
      return t('User', { context: 'role' })
  }
}

/** The state of an iCloud account, in the words the whole product uses. */
export function statusLabel(t: TFunction, status: AccountStatus): string {
  switch (status) {
    case 'new':
      return t('Waiting for first sync')
    case 'ok':
      return t('OK', { context: 'status' })
    case 'syncing':
      return t('Syncing', { context: 'status' })
    case 'needs_reauth':
      return t('Needs sign-in', { context: 'status' })
    case 'error':
      return t('Error', { context: 'status' })
    case 'disabled':
      return t('Disabled', { context: 'status' })
  }
}

export type AdminSection = Exclude<NavKey, 'photos' | 'albums' | 'search' | 'me'>

export function adminDescription(t: TFunction, section: AdminSection): string {
  switch (section) {
    case 'overview':
      return t('Whether backups are healthy, what needs attention, the vault and storage.')
    case 'accounts':
      return t('Each iCloud account has one owner and can have viewers.')
    case 'users':
      return t('Who can see which iCloud account, set per account.')
    case 'integrations':
      return t('Tell analysis services about new photos and let them write results back.')
    case 'system':
      return t('Network and HTTPS, sign-in and security, backup folders, notification channels.')
    case 'audit':
      return t('A record of sign-ins and changes to access and settings.')
    case 'about':
      return t('Version, updates and this host.')
  }
}

/** The line under an account's status on Me. */
export function accountStatusLine(
  t: TFunction,
  status: AccountStatus,
  values: { items: string; date: string; when: string },
): string {
  switch (status) {
    case 'needs_reauth':
      return t('Syncing paused since {date}. The {items} items already backed up are safe.', values)
    case 'error':
      return t(
        'Paused after repeated failures since {date}. The {items} items already backed up are safe.',
        values,
      )
    case 'ok':
      return t('{items} items, last synced {when}.', values)
    case 'syncing':
      return t('Syncing, {items} items backed up.', values)
    case 'new':
      return t('Waiting for the first sync.')
    case 'disabled':
      return t('Disabled. The {items} items backed up stay in the vault.', values)
  }
}

/** What the password meter says, by strength 0–4. */
export function strengthText(t: TFunction, level: 0 | 1 | 2 | 3 | 4): string {
  switch (level) {
    case 0:
      return t('Strength: too short')
    case 1:
      return t('Strength: weak')
    case 2:
      return t('Strength: fair')
    case 3:
      return t('Strength: good')
    case 4:
      return t('Strength: strong')
  }
}

/**
 * Clauses about different things in one line ("A needs sign-in; B failed to
 * sync"), joined the way the language joins them.
 */
export function joinClauses(t: TFunction, clauses: string[]): string {
  return clauses.reduce((joined, clause) => t('{clauses}; {clause}', { clauses: joined, clause }))
}

/** Names in a list ("Ming Wang, Hua"), as the reader's language lists them. */
export function joinNames(language: string, names: string[]): string {
  const parts = new Intl.ListFormat(language, {
    type: 'conjunction',
    style: 'narrow',
  }).formatToParts(names)
  const marked = parts
    .map((part) => (part.type === 'element' ? markValue(part.value) : part.value))
    .join('')
  return resolveValueMarks(marked, spacesBesideLatin(language))
}
