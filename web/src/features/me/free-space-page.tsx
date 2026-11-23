import { useTranslation } from 'react-i18next'

import { FreeSpaceIcon } from '@/components/icons/icons'
import { PageBody, PageHeader } from '@/components/shell/page'
import { NotBuilt } from '@/features/system/not-built'

/** Freeing iCloud storage: not built yet. */
export function Component() {
  const { t } = useTranslation()
  const title = t('Free up iCloud storage')
  return (
    <PageBody width="narrow">
      <PageHeader title={title} back={{ to: '/me', label: t('Me') }} bell={false} />
      <NotBuilt page={title} icon={<FreeSpaceIcon />} />
    </PageBody>
  )
}
