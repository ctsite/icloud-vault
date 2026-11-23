import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { AlertCircleIcon, LockIcon } from '@/components/icons/icons'
import { PageBody } from '@/components/shell/page'
import { usePageTitle } from '@/components/shell/page-title'
import { Button } from '@/components/ui/button'
import { EmptyState } from '@/components/ui/states'

export function ForbiddenPage() {
  const { t } = useTranslation()
  usePageTitle(t('forbidden.title'))
  return (
    <PageBody>
      <EmptyState
        as="h1"
        icon={<LockIcon />}
        title={t('forbidden.title')}
        className="py-12"
        action={
          <Button asChild size="sm">
            <Link to="/">{t('forbidden.action')}</Link>
          </Button>
        }
      >
        {t('forbidden.body')}
      </EmptyState>
    </PageBody>
  )
}

export function NotFoundPage() {
  const { t } = useTranslation()
  usePageTitle(t('notFound.title'))
  return (
    <PageBody>
      <EmptyState
        as="h1"
        icon={<AlertCircleIcon />}
        title={t('notFound.title')}
        className="py-12"
        action={
          <Button asChild size="sm">
            <Link to="/">{t('notFound.action')}</Link>
          </Button>
        }
      >
        {t('notFound.body')}
      </EmptyState>
    </PageBody>
  )
}
