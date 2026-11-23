import { useTranslation } from 'react-i18next'

import { useAttention } from '@/api/queries'
import { NavOverviewIcon } from '@/components/icons/nav-icons'
import { adminNav } from '@/components/shell/nav-config'
import { PageBody, PageHeader } from '@/components/shell/page'
import { Count } from '@/components/ui/badge'
import { RowLink } from '@/components/ui/row-link'
import { Dot } from '@/components/ui/status'
import { NotBuilt } from '@/features/system/not-built'
import { adminDescription, navLabel } from '@/i18n/labels'
import { formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'

/**
 * Administration › Overview. On phones this is also the way into the other
 * administration pages (there is no sidebar), so it lists them first.
 */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const attention = useAttention().data
  const needing = attention?.accounts.length ?? 0
  return (
    <PageBody>
      <PageHeader
        title={t('Overview')}
        description={adminDescription(t, 'overview')}
        back={{ to: '/me', label: t('Me') }}
        bell={desktop}
      />
      {desktop ? null : (
        <nav
          aria-label={t('Administration pages')}
          className="overflow-hidden rounded-xl border border-border bg-card"
        >
          {adminNav
            .filter((entry) => entry.key !== 'overview')
            .map((entry) => {
              const Icon = entry.icon
              return (
                <RowLink
                  key={entry.key}
                  to={entry.to}
                  trailing={
                    entry.key === 'accounts' && needing > 0 ? (
                      <>
                        <Count aria-hidden="true">{formatNumber(needing)}</Count>
                        <span className="sr-only">
                          {t('{count} need attention', {
                            defaultValue_one: '{count} needs attention',
                            count: needing,
                          })}
                        </span>
                      </>
                    ) : entry.key === 'about' && attention?.update ? (
                      <>
                        <Dot className="bg-primary" aria-hidden="true" />
                        <span className="sr-only">{t('New version available')}</span>
                      </>
                    ) : entry.key === 'system' && (attention?.systemWarnings ?? 0) > 0 ? (
                      <>
                        <Dot tone="warn" aria-hidden="true" />
                        <span className="sr-only">{t('Needs attention')}</span>
                      </>
                    ) : undefined
                  }
                >
                  <Icon className="text-muted-foreground" />
                  <span className="flex-1">{navLabel(t, entry.key)}</span>
                </RowLink>
              )
            })}
        </nav>
      )}
      <NotBuilt page={t('Overview')} icon={<NavOverviewIcon size={24} />} />
    </PageBody>
  )
}
