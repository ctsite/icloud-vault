import { useTranslation } from 'react-i18next'

import { HistoryIcon, TrashIcon } from '@/components/icons/icons'
import { NavAlbumsIcon } from '@/components/icons/nav-icons'
import { AccountFilterButton, AccountFilterMenu } from '@/components/shell/account-filter'
import { PageBody, PageHeader, TopBar } from '@/components/shell/page'
import { RowLink } from '@/components/ui/row-link'
import { NotBuilt } from '@/features/system/not-built'
import { useIsDesktop } from '@/lib/hooks'

/** Albums: iCloud's albums and folders. Not built yet; "Other" leads to the vault's views. */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  return (
    <>
      {desktop ? (
        <TopBar>
          <AccountFilterMenu />
        </TopBar>
      ) : null}
      <PageBody className="md:max-w-[1280px] md:gap-10">
        <PageHeader
          title={t('Albums')}
          bell={false}
          description={t(
            'Albums and folders from iCloud. Create albums in iCloud; they show up here after the next sync.',
          )}
          actions={desktop ? undefined : <AccountFilterButton />}
        />
        <NotBuilt
          page={t('Albums')}
          icon={<NavAlbumsIcon size={24} />}
          title={t("Albums aren't ready yet")}
          body={t('The album list comes in a later version.')}
          showLink={false}
        />
        <section aria-labelledby="albums-other" className="flex flex-col gap-3">
          <h2 id="albums-other" className="text-lg">
            {t('Other')}
          </h2>
          <div className="overflow-hidden rounded-xl border border-border bg-card md:max-w-[480px]">
            <RowLink to="/albums/from-icloud">
              <HistoryIcon className="text-muted-foreground" />
              <span className="flex-1">{t('Recently deleted in iCloud')}</span>
            </RowLink>
            <RowLink to="/albums/trash">
              <TrashIcon className="text-muted-foreground" />
              <span className="flex-1">{t('Trash')}</span>
            </RowLink>
          </div>
        </section>
      </PageBody>
    </>
  )
}
