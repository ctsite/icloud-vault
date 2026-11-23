import { useTranslation } from 'react-i18next'

import { PageBody, PageHeader } from '@/components/shell/page'
import { NotBuilt } from '@/features/system/not-built'

/** Placeholder: the full-screen viewer for one item (`/photo/:id`). */
export function Component() {
  const { t } = useTranslation()
  return (
    <main id="main" className="min-h-dvh bg-black text-white">
      <PageBody>
        <PageHeader title={t('Photos')} back={{ to: '/', label: t('Photos') }} bell={false} />
        <NotBuilt page={t('Photos')} />
      </PageBody>
    </main>
  )
}
