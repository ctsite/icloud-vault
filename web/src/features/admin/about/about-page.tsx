import { useTranslation } from 'react-i18next'

import { adminNav } from '@/components/shell/nav-config'
import { PageBody, PageHeader } from '@/components/shell/page'
import { NotBuilt } from '@/features/system/not-built'
import { adminDescription, navLabel } from '@/i18n/labels'
import { useIsDesktop } from '@/lib/hooks'

/** Placeholder: versions, update checks and upgrading. */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const entry = adminNav.find((item) => item.key === 'about')
  const Icon = entry?.icon
  const title = navLabel(t, 'about')
  return (
    <PageBody>
      <PageHeader
        title={title}
        description={adminDescription(t, 'about')}
        back={{ to: '/admin', label: t('Administration') }}
        bell={desktop}
      />
      <NotBuilt page={title} icon={Icon ? <Icon size={24} /> : undefined} />
    </PageBody>
  )
}
