import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { PackageIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { EmptyState } from '@/components/ui/states'

/** The honest state of a page that is not built yet: what it is, and where to go instead. */
export function NotBuilt({
  page,
  icon,
  title,
  body,
  showLink = true,
}: {
  page: string
  icon?: ReactNode
  title?: string
  body?: string
  showLink?: boolean
}) {
  const { t } = useTranslation()
  return (
    <EmptyState
      as="h2"
      icon={icon ?? <PackageIcon />}
      title={title ?? t("This page isn't ready yet")}
      className="py-12"
      action={
        showLink ? (
          <Button asChild size="sm">
            <Link to="/">{t('Back to Photos')}</Link>
          </Button>
        ) : undefined
      }
    >
      {body ??
        t(
          '“{page}” is still being built and comes in a later version. Meanwhile, go to Photos or Settings.',
          { page },
        )}
    </EmptyState>
  )
}
