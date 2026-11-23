import { useTranslation } from 'react-i18next'

import { PageBody, PageHeader } from '@/components/shell/page'
import { NotBuilt } from '@/features/system/not-built'

/** Placeholder (a full page without the navigation): the upgrade in progress and its result. */
export function Component() {
  const { t } = useTranslation()
  const title = t('Upgrading')
  return (
    <main id="main" className="mx-auto w-full max-w-[720px]">
      <PageBody width="narrow">
        <PageHeader title={title} back={{ to: '/me', label: t('Me') }} bell={false} />
        <NotBuilt page={title} />
      </PageBody>
    </main>
  )
}
