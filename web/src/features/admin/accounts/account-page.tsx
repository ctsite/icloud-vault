import { useTranslation } from 'react-i18next'

import { adminNav } from '@/components/shell/nav-config'
import { PageBody, PageHeader } from '@/components/shell/page'
import { NotBuilt } from '@/features/system/not-built'
import { adminDescription, navLabel } from '@/i18n/labels'
import { useIsDesktop } from '@/lib/hooks'

/** Placeholder: one account: current sync, history and failures, schedule, sync mode, iCloud space, Apple sign-in, who can see it, backup folder. */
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
