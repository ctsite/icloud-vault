import { useTranslation } from 'react-i18next'

import { PageBody, PageHeader } from '@/components/shell/page'
import { NotBuilt } from '@/features/system/not-built'

/** Placeholder: the browsers signed in as this user (`/me/sessions`). */
export function Component() {
  const { t } = useTranslation()
  const title = t('Signed-in browsers')
  return (
    <PageBody width="narrow">
      <PageHeader title={title} back={{ to: '/me', label: t('Me') }} bell={false} />
      <NotBuilt page={title} />
    </PageBody>
  )
}
