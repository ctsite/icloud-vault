import type { ComponentType } from 'react'

import type { NavIconProps } from '@/components/icons/nav-icons'
import {
  NavAboutIcon,
  NavAccountsIcon,
  NavAlbumsIcon,
  NavAuditIcon,
  NavIntegrationsIcon,
  NavMeIcon,
  NavOverviewIcon,
  NavPhotosIcon,
  NavSearchIcon,
  NavSystemIcon,
  NavUsersIcon,
} from '@/components/icons/nav-icons'

export type NavKey =
  | 'photos'
  | 'albums'
  | 'search'
  | 'me'
  | 'overview'
  | 'accounts'
  | 'users'
  | 'integrations'
  | 'system'
  | 'audit'
  | 'about'

export interface NavEntry {
  key: NavKey
  to: string
  /** Match only this exact path (index routes). */
  end?: boolean
  /** Other pages that belong to this entry, on desktops and on phones. */
  also?: { desktop?: readonly string[]; phone?: readonly string[] }
  icon: ComponentType<NavIconProps>
}

/** Whether a path is this entry's page, or one that belongs to it on this kind of screen. */
export function isNavCurrent(entry: NavEntry, path: string, phone: boolean): boolean {
  const under = (prefix: string) => path === prefix || path.startsWith(`${prefix}/`)
  if (entry.end ? path === entry.to : under(entry.to)) return true
  return (phone ? entry.also?.phone : entry.also?.desktop)?.some(under) ?? false
}

export const mainNav: readonly NavEntry[] = [
  { key: 'photos', to: '/', end: true, icon: NavPhotosIcon },
  // The hidden photos, the trash and what left iCloud are reached from
  // Albums › Other; on phones the last two from Me › Vault.
  {
    key: 'albums',
    to: '/albums',
    also: { desktop: ['/hidden', '/trash', '/left-icloud'], phone: ['/hidden'] },
    icon: NavAlbumsIcon,
  },
  { key: 'search', to: '/search', icon: NavSearchIcon },
  { key: 'me', to: '/me', also: { phone: ['/trash', '/left-icloud'] }, icon: NavMeIcon },
]

/** Shown to administrators and the super administrator only. */
export const adminNav: readonly NavEntry[] = [
  { key: 'overview', to: '/admin', end: true, icon: NavOverviewIcon },
  { key: 'accounts', to: '/admin/accounts', icon: NavAccountsIcon },
  { key: 'users', to: '/admin/users', icon: NavUsersIcon },
  { key: 'integrations', to: '/admin/integrations', icon: NavIntegrationsIcon },
  { key: 'system', to: '/admin/system', icon: NavSystemIcon },
  { key: 'audit', to: '/admin/audit', icon: NavAuditIcon },
  { key: 'about', to: '/admin/about', icon: NavAboutIcon },
]
