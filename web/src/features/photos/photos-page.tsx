import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { useAccounts, useCurrentUser } from '@/api/queries'
import { NavPhotosIcon } from '@/components/icons/nav-icons'
import {
  AccountFilterButton,
  AccountFilterChips,
  AccountFilterMenu,
} from '@/components/shell/account-filter'
import { PageBody, PageHeader, TopBar } from '@/components/shell/page'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { NotBuilt } from '@/features/system/not-built'
import { formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'

/**
 * Photos: the timeline. The shell around it is complete (search, account
 * filter, notices for the user's accounts); the timeline itself is not built.
 */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const user = useCurrentUser()
  const accounts = useAccounts().data?.items.filter((a) => a.status !== 'disabled') ?? []
  const items = accounts.reduce((sum, a) => sum + a.itemCount, 0)
  const firstSync = accounts.filter((a) => a.status === 'syncing' && !a.lastSuccessAt)
  const needsReauth = accounts.filter((a) => a.status === 'needs_reauth' && a.owner.id === user.id)

  return (
    <>
      {desktop ? (
        <TopBar>
          <AccountFilterMenu />
        </TopBar>
      ) : null}
      <PageBody className="md:pt-6">
        <div className="flex flex-col gap-4">
          <PageHeader
            title={t('nav.photos')}
            bell={false}
            description={
              accounts.length > 0
                ? t('photos.summary', {
                    count: accounts.length,
                    n: formatNumber(accounts.length),
                    items: formatNumber(items),
                  })
                : undefined
            }
            actions={desktop ? undefined : <AccountFilterButton />}
          />
          {desktop ? <AccountFilterChips /> : null}
          {needsReauth.map((account) => (
            <Alert key={account.id} tone="warn" className="flex-wrap">
              <div className="min-w-0 flex-[1_1_200px]">
                <p className="font-semibold">
                  {t('photos.reauthTitle', { account: account.name })}
                </p>
                <p className="text-cap text-muted-foreground">{t('photos.reauthBody')}</p>
              </div>
              {/* On phones the button wraps under the text and lines up with it. */}
              <Button variant="primary" asChild className="h-11 max-md:ml-8 md:h-10">
                <Link to={`/me/link-account?account=${encodeURIComponent(account.id)}`}>
                  {t('me.accounts.reauth')}
                </Link>
              </Button>
            </Alert>
          ))}
          {firstSync.map((account) => (
            <Alert key={account.id} tone="sync" className="items-center">
              <p>{t('photos.firstSync', { account: account.name })}</p>
            </Alert>
          ))}
        </div>
        <NotBuilt
          page={t('nav.photos')}
          icon={<NavPhotosIcon size={24} />}
          title={t('photos.notBuiltTitle')}
          body={t('photos.notBuiltBody')}
          showLink={false}
        />
      </PageBody>
    </>
  )
}
