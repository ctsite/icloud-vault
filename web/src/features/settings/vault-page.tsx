import { useTranslation } from 'react-i18next'

import { PageBody, PageHeader } from '@/components/shell/page'
import { VaultHealth } from '@/features/backup-health/vault-health'
import { VaultSpace } from '@/features/capacity/vault-space'
import { Vault } from '@/features/me/me-page'
import { adminDescription, navLabel } from '@/i18n/labels'

/**
 * Settings › Vault: what is kept only here and what was freed in iCloud
 * (said as part of a healthy backup, not as a warning), the way to free
 * iCloud storage, and the photos that left iCloud and the trash; then how
 * each account's backup is doing and the space its disks have left.
 */
export function Component() {
  const { t } = useTranslation()
  return (
    <PageBody width="narrow">
      <PageHeader title={navLabel(t, 'vault')} description={adminDescription(t, 'vault')} />
      <Vault always />
      {/* Cards side by side where there is room (420 px or more each), one above the other on phones. */}
      <div className="grid items-start gap-x-5 gap-y-6 [grid-template-columns:repeat(auto-fit,minmax(min(420px,100%),1fr))]">
        <VaultHealth />
        <VaultSpace />
      </div>
    </PageBody>
  )
}
