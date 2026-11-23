import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { AlertCircleIcon, LockIcon } from '@/components/icons/icons'
import { PageBody } from '@/components/shell/page'
import { usePageTitle } from '@/components/shell/page-title'
import { Button } from '@/components/ui/button'
import { EmptyState } from '@/components/ui/states'

export function ForbiddenPage() {
  const { t } = useTranslation()
  usePageTitle(t('Only administrators can see this page'))
  return (
    <PageBody>
      <EmptyState
        as="h1"
        icon={<LockIcon />}
        title={t('Only administrators can see this page')}
        className="py-12"
        action={
          <Button asChild size="sm">
            <Link to="/">{t('Back to Photos')}</Link>
          </Button>
        }
      >
        {t('Ask an administrator when a setting needs changing.')}
      </EmptyState>
    </PageBody>
  )
}

export function NotFoundPage() {
  const { t } = useTranslation()
  usePageTitle(t('Page not found'))
  return (
    <PageBody>
      <EmptyState
        as="h1"
        icon={<AlertCircleIcon />}
        title={t('Page not found')}
        className="py-12"
        action={
          <Button asChild size="sm">
            <Link to="/">{t('Back to Photos')}</Link>
          </Button>
        }
      >
        {t('The address may be mistyped, or the page has moved.')}
      </EmptyState>
    </PageBody>
  )
}
