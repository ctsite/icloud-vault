import { useTranslation } from 'react-i18next'

import { adminNav } from '@/components/shell/nav-config'
import { PageBody, PageHeader } from '@/components/shell/page'
import { NotBuilt } from '@/features/system/not-built'
import { adminDescription, navLabel } from '@/i18n/labels'
import { useIsDesktop } from '@/lib/hooks'

/** Placeholder: admin/accounts list: statuses, owner, viewers, last success and next run, trust expiry. */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const entry = adminNav.find((item) => item.key === 'accounts')
  const Icon = entry?.icon
  const title = navLabel(t, 'accounts')
  return (
    <PageBody>
      <PageHeader
        title={title}
        description={adminDescription(t, 'accounts')}
        back={{ to: '/admin', label: t('Administration') }}
        bell={desktop}
      />
      <NotBuilt page={title} icon={Icon ? <Icon size={24} /> : undefined} />
    </PageBody>
  )
}
