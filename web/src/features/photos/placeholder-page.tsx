import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { PageBody, PageHeader } from '@/components/shell/page'
import { NotBuilt } from '@/features/system/not-built'

/** A page under Albums › Other that is not built yet, with its breadcrumb. */
export function AlbumsPlaceholder({ title }: { title: string }) {
  const { t } = useTranslation()
  return (
    <PageBody className="md:pt-6">
      <nav
        aria-label={t('nav.breadcrumb')}
        className="flex items-center gap-1.5 text-sm text-muted-foreground"
      >
        <Link to="/albums" className="text-primary underline decoration-1 underline-offset-[3px]">
          {t('nav.albums')}
        </Link>
        <span aria-hidden="true">›</span>
        <span aria-current="page">{title}</span>
      </nav>
      <PageHeader title={title} />
      <NotBuilt page={title} />
    </PageBody>
  )
}
