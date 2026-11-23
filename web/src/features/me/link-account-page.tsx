import { useTranslation } from 'react-i18next'
import { useSearchParams } from 'react-router'

import { IdCardIcon } from '@/components/icons/icons'
import { PageBody, PageHeader } from '@/components/shell/page'
import { NotBuilt } from '@/features/system/not-built'

/** Linking an iCloud account, signing one in again, managing viewers: not built yet. */
export function Component() {
  const { t } = useTranslation()
  const [params] = useSearchParams()
  const title = params.has('viewers')
    ? t('placeholder.pages.viewers')
    : params.has('account')
      ? t('placeholder.pages.reauth')
      : t('placeholder.pages.linkAccount')
  return (
    <PageBody width="narrow">
      <PageHeader title={title} back={{ to: '/me', label: t('nav.me') }} bell={false} />
      <NotBuilt page={title} icon={<IdCardIcon />} />
    </PageBody>
  )
}
