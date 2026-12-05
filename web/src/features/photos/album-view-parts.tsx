/**
 * The parts of an album's page that the album pages share: the title and
 * the facts under it, the tile size kept between visits, the placeholders
 * while it loads, "not found" and "couldn't be loaded", and downloading the
 * whole list as one archive (album-hooks.ts).
 */
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { errorMessage } from '@/api/errors'
import { AlbumIcon } from '@/components/icons/icons'
import { BootSheet } from '@/components/shell/boot-frame'
import { BelowTopBar } from '@/components/shell/library-shell'
import { PageBody } from '@/components/shell/page'
import { usePageTitle } from '@/components/shell/page-title'
import { Button } from '@/components/ui/button'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { phoneColumns, rowTargets } from '@/features/library/grid/model'
import { useIsDesktop } from '@/lib/hooks'

import { useTileSize } from './album-hooks'
import { AlbumToolbar } from './album-toolbar'

/**
 * An album's title, the lines under it, and on the right (desktops) what
 * it holds. The way back and the tools are in the bars (album-toolbar.tsx).
 */
export function AlbumHeader({
  title,
  badge,
  lines,
  aside,
}: {
  title: string
  /** Beside the title (a shared album's "Not shared now"). */
  badge?: ReactNode
  lines?: ReactNode
  aside?: ReactNode
}) {
  usePageTitle(title)
  return (
    <div className="flex flex-wrap items-end gap-x-6 gap-y-2">
      <div className="flex min-w-0 flex-[1_1_320px] flex-col gap-2">
        {badge ? (
          <div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
            <h1 className="text-xl break-words md:text-[34px] md:leading-[42px]">{title}</h1>
            {badge}
          </div>
        ) : (
          <h1 className="text-xl break-words md:text-[34px] md:leading-[42px]">{title}</h1>
        )}
        {lines ? (
          <div className="flex flex-wrap items-center gap-x-4 gap-y-1 text-cap text-muted-foreground">
            {lines}
          </div>
        ) : null}
      </div>
      {aside ? <p className="text-cap text-muted-foreground max-md:hidden">{aside}</p> : null}
    </div>
  )
}

/** One fact under an album's title, with its icon. */
export function Fact({ icon, children }: { icon: ReactNode; children: ReactNode }) {
  return (
    <span className="inline-flex min-w-0 items-center gap-1.5 [&>svg]:shrink-0">
      {icon}
      <span className="min-w-0">{children}</span>
    </span>
  )
}

/** While the albums load: an album's page in placeholders (its bar, title, line and photos). */
export function Loading() {
  const desktop = useIsDesktop()
  const [size] = useTileSize()
  // Phones show an album in three columns.
  const shown = desktop ? size : 'large'
  return (
    <>
      {desktop ? (
        <BelowTopBar>
          <div aria-hidden="true" className="glass min-h-[52px] rounded-[26px]" />
        </BelowTopBar>
      ) : null}
      <div aria-busy="true" className={desktop ? 'px-5 pt-2 pb-28' : 'pt-3 pb-4'}>
        <div className="flex flex-col gap-2 pb-6 max-md:px-4 max-md:pb-3">
          <div className="flex h-9 items-center md:h-[42px]">
            <Skeleton className="h-6 w-48 rounded-full md:h-7 md:w-64" />
          </div>
          <div className="flex h-5 items-center">
            <Skeleton className="h-3 w-72 max-w-full rounded-full" />
          </div>
        </div>
        <div className="relative h-[calc(100dvh-var(--acting-bar))]">
          <BootSheet
            month={false}
            day={false}
            row={rowTargets[shown]}
            columns={phoneColumns[shown]}
            className="absolute inset-0"
          />
        </div>
      </div>
    </>
  )
}

export function NotFound() {
  const { t } = useTranslation()
  usePageTitle(t('Albums'))
  return (
    <>
      <AlbumToolbar trail={[{ to: '/albums', label: t('Albums') }]} current={t('Not found')} />
      <PageBody className="md:pt-2">
        <EmptyState
          icon={<AlbumIcon />}
          as="h1"
          title={t("This album wasn't found")}
          action={
            <Button asChild>
              <Link to="/albums">{t('Back to albums')}</Link>
            </Button>
          }
        >
          {t(
            "It may have been deleted in iCloud, or it belongs to an iCloud account you can't see.",
          )}
        </EmptyState>
      </PageBody>
    </>
  )
}

export function LoadError({ error, retry }: { error: unknown; retry: () => void }) {
  const { t } = useTranslation()
  usePageTitle(t('Albums'))
  return (
    <PageBody className="md:pt-6">
      <ErrorState
        as="h1"
        title={t("The albums couldn't be loaded")}
        action={<Button onClick={retry}>{t('Try again')}</Button>}
      >
        {errorMessage(t, error)}
      </ErrorState>
    </PageBody>
  )
}
