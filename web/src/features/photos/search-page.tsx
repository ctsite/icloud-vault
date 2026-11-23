import { useTranslation } from 'react-i18next'

import { SearchIcon } from '@/components/icons/icons'
import { NavSearchIcon } from '@/components/icons/nav-icons'
import { NotificationBell } from '@/components/shell/notification-center'
import { usePageTitle } from '@/components/shell/page-title'
import { NotBuilt } from '@/features/system/not-built'
import { useIsDesktop } from '@/lib/hooks'

/** Search: one large field. Results are not built yet. */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  usePageTitle(t('Search'))
  return (
    <>
      <div className="flex flex-col gap-2.5 border-b border-border px-4 pt-4 pb-5 md:px-8 md:pt-6">
        <h1 className="text-xl md:sr-only">{t('Search')}</h1>
        <form
          role="search"
          className="flex items-center gap-3"
          onSubmit={(event) => event.preventDefault()}
        >
          <div className="relative flex max-w-[720px] flex-1 items-center">
            <label htmlFor="search-page-input" className="sr-only">
              {t('Search')}
            </label>
            <SearchIcon className="pointer-events-none absolute left-3.5 text-muted-foreground" />
            <input
              id="search-page-input"
              type="search"
              placeholder={t('Search photos, albums, places, cameras')}
              className="h-12 w-full min-w-0 rounded-[10px] border border-input bg-card pr-3.5 pl-[46px] text-[16px] text-foreground"
            />
          </div>
          {desktop ? <NotificationBell /> : null}
        </form>
      </div>
      <div className="px-4 pt-6 pb-8 md:px-8 md:pb-14">
        <NotBuilt
          page={t('Search')}
          icon={<NavSearchIcon size={24} />}
          title={t("Search isn't ready yet")}
          body={t('Search and filters come in a later version.')}
          showLink={false}
        />
      </div>
    </>
  )
}
