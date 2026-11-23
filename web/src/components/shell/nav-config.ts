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
  icon: ComponentType<NavIconProps>
}

export const mainNav: readonly NavEntry[] = [
  { key: 'photos', to: '/', end: true, icon: NavPhotosIcon },
  { key: 'albums', to: '/albums', icon: NavAlbumsIcon },
  { key: 'search', to: '/search', icon: NavSearchIcon },
  { key: 'me', to: '/me', icon: NavMeIcon },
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
