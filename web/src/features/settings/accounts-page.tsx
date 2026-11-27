import { useTranslation } from 'react-i18next'

import { useCurrentUser } from '@/api/queries'
import { PageBody, PageHeader } from '@/components/shell/page'
import { Component as ManagedAccounts } from '@/features/admin/accounts/accounts-page'
import { MyAccounts, SharedWithMe } from '@/features/me/me-page'
import { adminDescription, navLabel } from '@/i18n/labels'

/**
 * Settings › iCloud accounts: one page for everyone. Administrators see
 * every account with its owner and can add one for anybody; others see the
 * accounts they own and the ones shared with them.
 */
export function Component() {
  const { t } = useTranslation()
  const user = useCurrentUser()
  if (user.role === 'admin' || user.role === 'super_admin') return <ManagedAccounts />
  return (
    <PageBody width="narrow">
      <PageHeader title={navLabel(t, 'accounts')} description={adminDescription(t, 'accounts')} />
      <MyAccounts />
      <SharedWithMe />
    </PageBody>
  )
}
