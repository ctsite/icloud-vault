/**
 * Where things are. The settings and administration space is under
 * `/settings`; the photo pages stay where they were. The addresses before
 * this layout (`/admin/...`, `/me/...`) redirect here (router.tsx), so
 * bookmarks keep working.
 */

/** The tabs of an iCloud account's page, each with its own address. */
export type AccountTab = 'overview' | 'photos' | 'files' | 'access' | 'sign-in'

export const paths = {
  timeline: '/',
  albums: '/albums',
  search: '/search',
  hidden: '/hidden',
  files: '/files',
  /** A drive's top level. */
  drive: (accountId: string) => `/files/drives/${encodeURIComponent(accountId)}`,
  folder: (id: string) => `/files/folders/${encodeURIComponent(id)}`,
  filesTrash: '/files/trash',
  filesLeft: '/files/left-icloud',
  /** A file's preview; `from` names the folder whose files it steps through. */
  file: (id: string, from?: string) =>
    `/file/${encodeURIComponent(id)}${from ? `?${new URLSearchParams({ in: from }).toString()}` : ''}`,
  notifications: '/notifications',
  settings: '/settings',
  overview: '/settings/overview',
  /** The overview's storage: every disk, its forecast and each account's use of it. */
  overviewStorage: '/settings/overview#storage',
  accounts: '/settings/accounts',
  account: (id: string, tab: AccountTab = 'overview') =>
    `/settings/accounts/${encodeURIComponent(id)}${tab === 'overview' ? '' : `/${tab}`}`,
  vault: '/settings/vault',
  security: '/settings/security',
  appearance: '/settings/appearance',
  notificationSettings: '/settings/notifications',
  users: '/settings/users',
  user: (id: string) => `/settings/users/${encodeURIComponent(id)}`,
  integrations: '/settings/integrations',
  system: (section?: string) => `/settings/system${section ? `/${section}` : ''}`,
  audit: '/settings/audit',
  about: '/settings/about',
} as const
