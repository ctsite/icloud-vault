import { useTranslation } from 'react-i18next'

import { PageBody, PageHeader } from '@/components/shell/page'
import { NotBuilt } from '@/features/system/not-built'

/** Placeholder: the hidden photos, behind the password. */
export function Component() {
  const { t } = useTranslation()
  const title = t('Albums')
  return (
    <PageBody>
      <PageHeader title={title} back={{ to: '/albums', label: t('Albums') }} bell={false} />
      <NotBuilt page={title} />
    </PageBody>
  )
}
