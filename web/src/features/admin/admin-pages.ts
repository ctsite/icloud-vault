import { adminNav, type NavKey } from '@/components/shell/nav-config'

export type AdminSection = Exclude<NavKey, 'photos' | 'albums' | 'search' | 'me' | 'overview'>

/** The URL segment of each administration page under /admin. */
export const adminSections: Record<string, AdminSection> = {
  accounts: 'accounts',
  users: 'users',
  integrations: 'integrations',
  system: 'system',
  audit: 'audit',
  about: 'about',
}

export { adminNav }
