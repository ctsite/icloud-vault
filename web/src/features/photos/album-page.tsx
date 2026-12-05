import { useMutation } from '@tanstack/react-query'
import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useParams } from 'react-router'

import { useAlbums, useFacets, useLibraryCounts } from '@/api/albums'
import { downloadArchive } from '@/api/downloads'
import { errorMessage } from '@/api/errors'
import { libraryApi } from '@/api/library'
import type { AlbumSummary, SharedLibrarySummary, SmartAlbumKind } from '@/api/types'
import {
  AlbumIcon,
  CalendarIcon,
  ChevronsUpDownIcon,
  DownloadIcon,
  FolderIcon,
} from '@/components/icons/icons'
import { AccountFilterButton, AccountFilterMenu } from '@/components/shell/account-filter'
import { BootSheet } from '@/components/shell/boot-frame'
import { BelowTopBar, PhoneTopRight } from '@/components/shell/library-shell'
import { PageBody } from '@/components/shell/page'
import { usePageTitle } from '@/components/shell/page-title'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { savedSize, saveSize } from '@/features/library/grid/memory'
import { phoneColumns, rowTargets } from '@/features/library/grid/model'
import { useGridSelection } from '@/features/library/grid/selection'
import { PhotoGrid, type GridSize } from '@/features/library/photo-grid'
import { listSource, type ListSource } from '@/features/library/list-source'
import { joinNames } from '@/i18n/labels'
import { formatDay, formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'

import { AlbumGrid, AlbumsAndFolders } from './album-grid'
import { AccountMark } from './album-parts'
import { albumTree, ancestorsOf, childrenOf, type AlbumTree } from './album-tree'
import { AlbumToolbar, GlassDivider, PhoneBack, TileSizes } from './album-toolbar'
import { GridTop, ListLayout, SelectButton } from './list-chrome'
import { isSmartKind, smartCount, smartName, smartParams } from './smart-albums'
import { useAccountMap, useChosenAccount } from './use-account-map'

/** The most items one download archive takes (docs/api/viewer.md). */
const archiveLimit = 5000

/**
 * An album, a folder, a smart album or a shared library: the items in a
 * grid that opens the viewer within this list, or a folder's albums.
 * Routes: `/albums/:id`, `/albums/smart/:kind`, `/albums/shared/:libraryId`.
 */
export function Component() {
  const { id, kind, libraryId } = useParams()
  if (kind !== undefined) return <SmartAlbumPage kind={kind} />
  if (libraryId !== undefined) return <SharedLibraryPage id={libraryId} />
  return <AlbumPage id={id ?? ''} />
}

/**
 * An album's title, the lines under it, and on the right (desktops) what
 * it holds. The way back and the tools are in the bars (album-toolbar.tsx).
 */
function AlbumHeader({
  title,
  lines,
  aside,
}: {
  title: string
  lines?: ReactNode
  aside?: ReactNode
}) {
  usePageTitle(title)
  return (
    <div className="flex flex-wrap items-end gap-x-6 gap-y-2">
      <div className="flex min-w-0 flex-[1_1_320px] flex-col gap-2">
        <h1 className="text-xl break-words md:text-[34px] md:leading-[42px]">{title}</h1>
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
function Fact({ icon, children }: { icon: ReactNode; children: ReactNode }) {
  return (
    <span className="inline-flex min-w-0 items-center gap-1.5 [&>svg]:shrink-0">
      {icon}
      <span className="min-w-0">{children}</span>
    </span>
  )
}

/** The tile size the viewer chose, kept between visits (as on the timeline). */
function useTileSize(): [GridSize, (size: GridSize) => void] {
  const [size, setSize] = useState<GridSize>(savedSize)
  return [
    size,
    (next) => {
      saveSize(next)
      setSize(next)
    },
  ]
}

/** While the albums load: an album's page in placeholders (its bar, title, line and photos). */
function Loading() {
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

function NotFound() {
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

function LoadError({ error, retry }: { error: unknown; retry: () => void }) {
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

function AlbumPage({ id }: { id: string }) {
  const albums = useAlbums()
  if (albums.isError) return <LoadError error={albums.error} retry={() => void albums.refetch()} />
  if (!albums.data) return <Loading />
  const tree = albumTree(albums.data.albums)
  const album = tree.byId.get(id)
  if (!album) return <NotFound />
  return album.kind === 'folder' ? (
    <FolderView tree={tree} folder={album} />
  ) : (
    // A new album starts choosing again: nothing chosen in another list stays chosen.
    <AlbumView key={album.id} tree={tree} album={album} />
  )
}

function useTrail(tree: AlbumTree, album: AlbumSummary) {
  const { t } = useTranslation()
  return [
    { to: '/albums', label: t('Albums') },
    ...ancestorsOf(tree, album.id).map((folder) => ({
      to: `/albums/${encodeURIComponent(folder.id)}`,
      label: folder.name ?? t('Untitled folder'),
    })),
  ]
}

function FolderView({ tree, folder }: { tree: AlbumTree; folder: AlbumSummary }) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const trail = useTrail(tree, folder)
  const children = childrenOf(tree, folder.id)
  const name = folder.name ?? t('Untitled folder')
  const back = trail.at(-1) ?? { to: '/albums', label: t('Albums') }
  return (
    <>
      {desktop ? <AlbumToolbar trail={trail} current={name} /> : <PhoneBack {...back} />}
      <PageBody className="md:max-w-[1280px] md:pt-2">
        <AlbumHeader
          title={name}
          lines={
            <AlbumsAndFolders
              albums={children.filter((a) => a.kind === 'album').length}
              folders={children.filter((a) => a.kind === 'folder').length}
            />
          }
        />
        {children.length ? (
          <AlbumGrid tree={tree} albums={children} />
        ) : (
          <EmptyState icon={<FolderIcon />} title={t('This folder is empty')} as="h2">
            {t('Albums put in it in iCloud show up here after the next sync.')}
          </EmptyState>
        )}
      </PageBody>
    </>
  )
}

/** "14 Nov – 16 Nov, 128 items", or one day, or only the size. */
function useAlbumLine(album: AlbumSummary): string {
  const { t, i18n } = useTranslation()
  const n = formatNumber(album.count)
  const count = album.count
  if (!album.firstDay || !album.lastDay) {
    return t('{n} items', { count, n, defaultValue_one: '{n} item' })
  }
  const from = formatDay(`${album.firstDay}T12:00:00`, i18n.language)
  const to = formatDay(`${album.lastDay}T12:00:00`, i18n.language)
  if (from === to) {
    return t('{date}, {n} items', { count, n, date: from, defaultValue_one: '{date}, {n} item' })
  }
  return t('{from} – {to}, {n} items', {
    count,
    n,
    from,
    to,
    defaultValue_one: '{from} – {to}, {n} item',
  })
}

class TooBig extends Error {}

/** Saves the whole list as one archive of originals (at most 5,000 items). */
function useDownloadAll(source: ListSource) {
  return useMutation({
    mutationFn: async () => {
      const ids: string[] = []
      let after: string | null = null
      do {
        const page = await libraryApi.page(source, after ? { after } : {}, 500)
        ids.push(...page.items.map((item) => item.id))
        after = page.next
      } while (after && ids.length <= archiveLimit)
      if (ids.length > archiveLimit) throw new TooBig()
      await downloadArchive(ids)
    },
  })
}

/** "128 items: 119 photos and 9 videos", from the list's facets. */
function useWhatItHolds(source: ListSource, count: number): string {
  const { t } = useTranslation()
  const videos = useFacets(source).data?.media.video
  const n = formatNumber(count)
  if (videos === undefined || videos === 0 || videos === count) {
    return t('{n} items', { count, n, defaultValue_one: '{n} item' })
  }
  return t('{n} items: {photos} photos and {videos} videos', {
    n,
    photos: formatNumber(count - videos),
    videos: formatNumber(videos),
  })
}

function AlbumView({ tree, album }: { tree: AlbumTree; album: AlbumSummary }) {
  const { t, i18n } = useTranslation()
  const desktop = useIsDesktop()
  const accounts = useAccountMap()
  const account = accounts.get(album.accountId)
  const trail = useTrail(tree, album)
  const name = album.name ?? t('Untitled album')
  const line = useAlbumLine(album)
  const source = listSource({ album: album.id })
  const holds = useWhatItHolds(source, album.count)
  const download = useDownloadAll(source)
  const selection = useGridSelection()
  const [size, setSize] = useTileSize()
  const back = trail.at(-1) ?? { to: '/albums', label: t('Albums') }
  const days =
    album.firstDay && album.lastDay
      ? album.firstDay === album.lastDay
        ? formatDay(`${album.firstDay}T12:00:00`, i18n.language)
        : t('{from} – {to}', {
            from: formatDay(`${album.firstDay}T12:00:00`, i18n.language),
            to: formatDay(`${album.lastDay}T12:00:00`, i18n.language),
          })
      : null
  const failure = download.error ? (
    <Alert tone="err" role="alert">
      <p>
        {download.error instanceof TooBig
          ? t(
              'This album has more than {max} items, more than one download can hold. Download them in smaller sets from the timeline.',
              { max: formatNumber(archiveLimit) },
            )
          : errorMessage(t, download.error)}
      </p>
    </Alert>
  ) : null
  const empty = album.count === 0
  const header = (
    <AlbumHeader
      title={name}
      aside={holds}
      lines={
        desktop ? (
          <>
            {days ? <Fact icon={<CalendarIcon size={16} />}>{days}</Fact> : null}
            {account ? (
              <Fact icon={<AccountMark account={account} />}>
                {t('From {accounts}', { accounts: account.name })}
              </Fact>
            ) : null}
            <Fact icon={<ChevronsUpDownIcon size={16} />}>
              {t('In the same order as in iCloud')}
            </Fact>
          </>
        ) : (
          <span className="flex flex-col gap-1.5">
            <span className="text-sm text-foreground">{line}</span>
            {account ? (
              <Fact icon={<AccountMark account={account} />}>
                {t('From {account}, in the same order as in iCloud', { account: account.name })}
              </Fact>
            ) : null}
          </span>
        )
      }
    />
  )
  const grid = (
    <PhotoGrid
      source={source}
      label={name}
      grouping="none"
      selection={selection}
      // The design's three columns of an album on phones.
      size={desktop ? size : 'large'}
      onSizeChange={desktop ? setSize : undefined}
      top={
        <GridTop>
          {header}
          {failure}
        </GridTop>
      }
      empty={
        <EmptyState
          icon={<AlbumIcon />}
          title={t('This album is empty')}
          as="h2"
          className="max-md:mx-4"
        >
          {t('Photos added to it in iCloud show up here after the next sync.')}
        </EmptyState>
      }
    />
  )
  if (!desktop) {
    return (
      <ListLayout selection={selection}>
        <PhoneBack {...back} />
        {selection.active ? null : (
          <PhoneTopRight>
            <div className="glass flex h-12 items-center gap-0.5 rounded-full p-0.5">
              <Button
                variant="on-glass"
                size="icon-glass"
                aria-label={t('Download the album')}
                disabled={download.isPending || empty}
                onClick={() => download.mutate()}
              >
                <DownloadIcon />
              </Button>
              <SelectButton
                selection={selection}
                variant="on-glass"
                className="h-11 rounded-full px-4"
                disabled={empty}
              />
            </div>
          </PhoneTopRight>
        )}
        {grid}
      </ListLayout>
    )
  }
  return (
    <ListLayout selection={selection}>
      <AlbumToolbar trail={trail} current={name}>
        <TileSizes size={size} onChange={setSize} />
        <GlassDivider />
        <SelectButton selection={selection} variant="on-glass" disabled={empty} />
        <Button
          variant="on-glass"
          disabled={download.isPending || empty}
          onClick={() => download.mutate()}
        >
          <DownloadIcon />
          {download.isPending ? t('Preparing the download…') : t('Download the album')}
        </Button>
      </AlbumToolbar>
      {grid}
    </ListLayout>
  )
}

function SmartAlbumPage({ kind }: { kind: string }) {
  if (!isSmartKind(kind)) return <NotFound />
  return <SmartAlbumForAccount kind={kind} />
}

/** A smart album per kind and account: choosing starts again when either changes. */
function SmartAlbumForAccount({ kind }: { kind: SmartAlbumKind }) {
  const account = useChosenAccount()
  return <SmartAlbum key={`${kind}:${account ?? ''}`} kind={kind} />
}

function SmartAlbum({ kind }: { kind: SmartAlbumKind }) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const account = useChosenAccount()
  const accounts = account ? [account] : undefined
  const counts = useLibraryCounts(accounts)
  const selection = useGridSelection()
  const [size, setSize] = useTileSize()
  const name = smartName(t, kind)
  const count = counts.data?.smart[kind]
  const source = listSource({ ...smartParams(kind), accounts })
  const back = account ? `/albums?account=${encodeURIComponent(account)}` : '/albums'
  return (
    <ListLayout selection={selection}>
      {desktop ? (
        <AlbumToolbar trail={[{ to: back, label: t('Albums') }]} current={name}>
          <AccountFilterMenu className="h-10" />
          <TileSizes size={size} onChange={setSize} />
          <GlassDivider />
          <SelectButton selection={selection} variant="on-glass" disabled={!count} />
        </AlbumToolbar>
      ) : (
        <>
          <PhoneBack to={back} label={t('Albums')} />
          {/* The account filter stays while choosing (a new account starts choosing again). */}
          <PhoneTopRight>
            <div className="glass flex h-12 items-center gap-0.5 rounded-full p-0.5 empty:hidden">
              <AccountFilterButton />
              {selection.active ? null : (
                <SelectButton
                  selection={selection}
                  variant="on-glass"
                  className="h-11 rounded-full px-4"
                  disabled={!count}
                />
              )}
            </div>
          </PhoneTopRight>
        </>
      )}
      <PhotoGrid
        source={source}
        label={name}
        selection={selection}
        size={desktop ? size : undefined}
        onSizeChange={desktop ? setSize : undefined}
        top={
          <GridTop>
            <AlbumHeader
              title={name}
              lines={count === undefined ? undefined : smartCount(t, kind, count)}
            />
          </GridTop>
        }
        empty={
          <EmptyState
            icon={<AlbumIcon />}
            title={t('Nothing here yet')}
            as="h2"
            className="max-md:mx-4"
          >
            {t('This fills up by itself as matching photos and videos arrive from iCloud.')}
          </EmptyState>
        }
      />
    </ListLayout>
  )
}

function SharedLibraryPage({ id }: { id: string }) {
  const albums = useAlbums()
  if (albums.isError) return <LoadError error={albums.error} retry={() => void albums.refetch()} />
  if (!albums.data) return <Loading />
  const library = albums.data.sharedLibraries.find((l) => l.id === id)
  if (!library) return <NotFound />
  return <SharedLibrary key={library.id} library={library} />
}

function SharedLibrary({ library }: { library: SharedLibrarySummary }) {
  const { t, i18n } = useTranslation()
  const desktop = useIsDesktop()
  const accounts = useAccountMap()
  const selection = useGridSelection()
  const [size, setSize] = useTileSize()
  const name = library.name ?? t('iCloud Shared Library')
  const from = library.accountIds.map((id) => accounts.get(id)).filter((a) => a !== undefined)
  const source = listSource({ library: library.id })
  const empty = library.count === 0
  return (
    <ListLayout selection={selection}>
      {desktop ? (
        <AlbumToolbar trail={[{ to: '/albums', label: t('Albums') }]} current={name}>
          <TileSizes size={size} onChange={setSize} />
          <GlassDivider />
          <SelectButton selection={selection} variant="on-glass" disabled={empty} />
        </AlbumToolbar>
      ) : (
        <>
          <PhoneBack to="/albums" label={t('Albums')} />
          {selection.active ? null : (
            <PhoneTopRight>
              <SelectButton
                selection={selection}
                variant="glass"
                className="h-12 rounded-full px-4"
                disabled={empty}
              />
            </PhoneTopRight>
          )}
        </>
      )}
      <PhotoGrid
        source={source}
        label={name}
        selection={selection}
        size={desktop ? size : undefined}
        onSizeChange={desktop ? setSize : undefined}
        top={
          <GridTop>
            <AlbumHeader
              title={name}
              lines={
                <>
                  <span>
                    {library.lastAddedAt
                      ? t('{n} items, last added {date}', {
                          count: library.count,
                          n: formatNumber(library.count),
                          date: formatDay(library.lastAddedAt, i18n.language),
                          defaultValue_one: '{n} item, last added {date}',
                        })
                      : t('{n} items', {
                          count: library.count,
                          n: formatNumber(library.count),
                          defaultValue_one: '{n} item',
                        })}
                  </span>
                  {from.length ? (
                    <span>
                      {t('From {accounts}', {
                        accounts: joinNames(
                          i18n.language,
                          from.map((a) => a.name),
                        ),
                      })}
                    </span>
                  ) : null}
                </>
              }
            />
          </GridTop>
        }
        empty={
          <EmptyState
            icon={<AlbumIcon />}
            title={t('Nothing here yet')}
            as="h2"
            className="max-md:mx-4"
          >
            {t('Photos added to the shared library in iCloud show up here after the next sync.')}
          </EmptyState>
        }
      />
    </ListLayout>
  )
}
