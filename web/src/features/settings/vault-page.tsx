import { useTranslation } from 'react-i18next'

import { PageBody, PageHeader } from '@/components/shell/page'
import { Vault } from '@/features/me/me-page'
import { adminDescription, navLabel } from '@/i18n/labels'

/**
 * Settings › Vault: what is kept only here and what was freed in iCloud
 * (said as part of a healthy backup, not as a warning), the way to free
 * iCloud storage, and the photos that left iCloud and the trash.
 */
export function Component() {
  const { t } = useTranslation()
  return (
    <PageBody width="narrow">
      <PageHeader title={navLabel(t, 'vault')} description={adminDescription(t, 'vault')} />
      <Vault always />
    </PageBody>
  )
}
