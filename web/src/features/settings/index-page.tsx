import { Navigate } from 'react-router'

import { useCurrentUser } from '@/api/queries'
import { paths } from '@/app/paths'
import { SettingsPhoneList } from '@/components/shell/settings-shell'
import { Component as Overview } from '@/features/admin/overview-page'
import { useIsDesktop } from '@/lib/hooks'

/**
 * `/settings`: on a phone, the list of the space's pages; on a desktop, the
 * overview for administrators and the iCloud accounts for everyone else
 * (their first page; the list is always beside it).
 */
export function Component() {
  const desktop = useIsDesktop()
  const user = useCurrentUser()
  const admin = user.role === 'admin' || user.role === 'super_admin'
  if (!desktop) return <SettingsPhoneList />
  if (admin) return <Overview />
  return <Navigate to={paths.accounts} replace />
}
