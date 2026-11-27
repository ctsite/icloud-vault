import type { ComponentType } from 'react'

import { paths } from '@/app/paths'
import type { NavIconProps } from '@/components/icons/nav-icons'
import {
  NavAboutIcon,
  NavAccountsIcon,
  NavAlbumsIcon,
  NavAppearanceIcon,
  NavAuditIcon,
  NavBellIcon,
  NavFilesIcon,
  NavIntegrationsIcon,
  NavMeIcon,
  NavOverviewIcon,
  NavPhotosIcon,
  NavSystemIcon,
  NavUsersIcon,
  NavVaultIcon,
} from '@/components/icons/nav-icons'
import { features } from '@/lib/features'

export type NavKey =
  | 'photos'
  | 'albums'
  | 'files'
  | 'search'
  | 'overview'
  | 'accounts'
  | 'vault'
  | 'security'
  | 'appearance'
  | 'notifications'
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
  /** Other pages that belong to this entry. */
  also?: readonly string[]
  icon: ComponentType<NavIconProps>
}

/** Whether a path is this entry's page, or one that belongs to it. */
export function isNavCurrent(entry: NavEntry, path: string): boolean {
  const under = (prefix: string) => path === prefix || path.startsWith(`${prefix}/`)
  if (entry.end ? path === entry.to : under(entry.to)) return true
  return entry.also?.some(under) ?? false
}

/**
 * The photo pages' navigation: the top bar on desktops, the tab bar on
 * phones. The hidden photos, the trash and what left iCloud are reached
 * from Albums › Other, so they belong to Albums. Files keeps its place but
 * is shown only with its feature flag.
 */
export const libraryNav: readonly NavEntry[] = [
  { key: 'photos', to: paths.timeline, end: true, icon: NavPhotosIcon },
  {
    key: 'albums',
    to: paths.albums,
    also: ['/hidden', '/trash', '/left-icloud'],
    icon: NavAlbumsIcon,
  },
  ...(features.files ? [{ key: 'files' as const, to: paths.files, icon: NavFilesIcon }] : []),
]

export interface NavGroup {
  /** The group's heading; null for the first group. */
  label: 'mine' | 'administration' | null
  entries: readonly NavEntry[]
}

/**
 * The list of the settings and administration space, the only side list of
 * the site. Everyone: iCloud accounts, the vault and their own settings;
 * administrators also the overview and the administration group.
 */
export function settingsNav(admin: boolean): readonly NavGroup[] {
  const first: NavEntry[] = [
    { key: 'accounts', to: paths.accounts, icon: NavAccountsIcon },
    { key: 'vault', to: paths.vault, icon: NavVaultIcon },
  ]
  if (admin) {
    first.unshift({
      key: 'overview',
      to: paths.settings,
      end: true,
      also: [paths.overview],
      icon: NavOverviewIcon,
    })
  }
  const groups: NavGroup[] = [
    { label: null, entries: first },
    {
      label: 'mine',
      entries: [
        { key: 'security', to: paths.security, icon: NavMeIcon },
        { key: 'appearance', to: paths.appearance, icon: NavAppearanceIcon },
        { key: 'notifications', to: paths.notificationSettings, icon: NavBellIcon },
      ],
    },
  ]
  if (admin) {
    groups.push({
      label: 'administration',
      entries: [
        { key: 'users', to: paths.users, icon: NavUsersIcon },
        { key: 'integrations', to: paths.integrations, icon: NavIntegrationsIcon },
        { key: 'system', to: paths.system(), icon: NavSystemIcon },
        { key: 'audit', to: paths.audit, icon: NavAuditIcon },
        { key: 'about', to: paths.about, icon: NavAboutIcon },
      ],
    })
  }
  return groups
}
