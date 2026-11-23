import { useTranslation } from 'react-i18next'
import { useParams } from 'react-router'

import { adminSections } from './admin-pages'

import { adminNav } from '@/components/shell/nav-config'
import { PageBody, PageHeader } from '@/components/shell/page'
import { NotBuilt } from '@/features/system/not-built'
import { adminDescription, navLabel } from '@/i18n/labels'
import { NotFoundPage } from '@/features/system/status-pages'
import { useIsDesktop } from '@/lib/hooks'

/** One administration page (accounts, users, integrations, system, audit, about): not built yet. */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const { section = '' } = useParams()
  const key = adminSections[section]
  if (!key) return <NotFoundPage />
  const entry = adminNav.find((item) => item.key === key)
  const Icon = entry?.icon
  const title = navLabel(t, key)
  return (
    <PageBody>
      <PageHeader
        title={title}
        description={adminDescription(t, key)}
        back={{ to: '/admin', label: t('Administration') }}
        bell={desktop}
      />
      <NotBuilt page={title} icon={Icon ? <Icon size={24} /> : undefined} />
    </PageBody>
  )
}
