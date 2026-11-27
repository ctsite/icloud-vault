import { useMutation } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useParams } from 'react-router'

import { useAlbums, useLibraryCounts } from '@/api/albums'
import { downloadArchive } from '@/api/downloads'
import { errorMessage } from '@/api/errors'
import { libraryApi } from '@/api/library'
import type { AlbumSummary, SharedLibrarySummary, SmartAlbumKind } from '@/api/types'
import { AlbumIcon, ChevronLeftIcon, DownloadIcon, FolderIcon } from '@/components/icons/icons'
import { AccountFilterButton, AccountFilterMenu } from '@/components/shell/account-filter'
import { PageBody, PageHeader } from '@/components/shell/page'
import { usePageTitle } from '@/components/shell/page-title'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { useGridSelection } from '@/features/library/grid/selection'
import { PhotoGrid } from '@/features/library/photo-grid'
import { listSource, type ListSource } from '@/features/library/list-source'
import { joinNames } from '@/i18n/labels'
import { formatDay, formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'

import { AlbumGrid, AlbumsAndFolders } from './album-grid'
import { AccountMark, Breadcrumb, CoverImage } from './album-parts'
import { albumTree, ancestorsOf, childrenOf, type AlbumTree } from './album-tree'
import { GridTop, ListLayout, ListTop, SelectButton } from './list-chrome'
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

function DesktopTop({ filter = false }: { filter?: boolean }) {
  return <ListTop>{filter ? <AccountFilterMenu /> : null}</ListTop>
}

/** The page's title and the lines under it (desktop), or the phone's header with its back link. */
function ListHeader({
  title,
  trail,
  lines,
  actions,
  filter = false,
}: {
  title: string
  trail: { to: string; label: string }[]
  lines?: ReactNode
  actions?: ReactNode
  filter?: boolean
}) {
  const desktop = useIsDesktop()
  const back = trail.at(-1) ?? { to: '/albums', label: '' }
  if (!desktop) {
    return (
      <PageHeader
        title={title}
        back={back}
        actions={
          <>
            {filter ? <AccountFilterButton /> : null}
            {actions}
          </>
        }
        description={lines ? <span className="flex flex-col gap-1">{lines}</span> : undefined}
      />
    )
  }
  return (
    <div className="flex flex-col gap-3">
      <Breadcrumb trail={trail} current={title} />
      <PageHeader
        title={title}
        description={lines ? <span className="flex flex-col gap-1">{lines}</span> : undefined}
        actions={actions}
      />
    </div>
  )
}

function Loading() {
  return (
    <PageBody className="md:pt-6">
      <div aria-busy="true" className="flex flex-col gap-6">
        <Skeleton className="h-6 w-48" />
        <Skeleton className="h-40 w-full rounded-xl" />
      </div>
    </PageBody>
  )
}

function NotFound() {
  const { t } = useTranslation()
  usePageTitle(t('Albums'))
  return (
    <>
      <DesktopTop />
      <PageBody className="md:pt-6">
        <Breadcrumb trail={[{ to: '/albums', label: t('Albums') }]} current={t('Not found')} />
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
  const trail = useTrail(tree, folder)
  const children = childrenOf(tree, folder.id)
  const name = folder.name ?? t('Untitled folder')
  return (
    <>
      <DesktopTop />
      <PageBody className="md:max-w-[1280px] md:pt-6">
        <ListHeader
          title={name}
          trail={trail}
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

function AlbumView({ tree, album }: { tree: AlbumTree; album: AlbumSummary }) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const accounts = useAccountMap()
  const account = accounts.get(album.accountId)
  const trail = useTrail(tree, album)
  const name = album.name ?? t('Untitled album')
  const line = useAlbumLine(album)
  const source = listSource({ album: album.id })
  const download = useDownloadAll(source)
  const selection = useGridSelection()
  usePageTitle(name)
  const from = account ? (
    <span className="flex min-w-0 items-center gap-2">
      <AccountMark account={account} />
      <span>{t('From {account}, in the same order as in iCloud', { account: account.name })}</span>
    </span>
  ) : null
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
  const grid = (top: ReactNode) => (
    <PhotoGrid
      source={source}
      label={name}
      grouping="none"
      selection={selection}
      // The design's three columns of an album on phones.
      size={desktop ? undefined : 'large'}
      top={top}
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
    const back = trail.at(-1) ?? { to: '/albums', label: t('Albums') }
    return (
      <>
        <ListTop selection={selection} />
        <div className={selection.active ? 'pb-[132px]' : 'pb-4'}>
          {grid(
            <>
              <div className="relative h-[248px] shrink-0 overflow-hidden">
                <CoverImage cover={album.covers[0]} sizes="100vw" className="absolute inset-0" />
                <div
                  aria-hidden="true"
                  className="absolute inset-0 bg-linear-to-b from-photo-badge/50 via-transparent via-40% to-photo-badge"
                />
                <div className="absolute inset-x-2 top-2 flex justify-between">
                  <Button
                    variant="glass-thin"
                    asChild
                    className="h-11 gap-1 rounded-full pr-3.5 pl-2"
                  >
                    <Link to={back.to}>
                      <ChevronLeftIcon />
                      {back.label}
                    </Link>
                  </Button>
                  <SelectButton
                    selection={selection}
                    variant="glass-thin"
                    className="h-11 rounded-full px-4"
                    disabled={empty}
                  />
                </div>
                <div className="absolute inset-x-4 bottom-3.5 text-white">
                  <h1 className="text-xl [text-shadow:0_1px_8px_var(--photo-badge)]">{name}</h1>
                  <p className="text-sm">{line}</p>
                </div>
              </div>
              <div className="flex items-center gap-2.5 px-4 py-1.5 text-cap text-muted-foreground">
                <span className="min-w-0 flex-1">{from}</span>
                <Button
                  variant="ghost"
                  size="touch"
                  aria-label={t('Download the album')}
                  disabled={download.isPending || empty}
                  onClick={() => download.mutate()}
                >
                  <DownloadIcon />
                </Button>
              </div>
              {failure ? <div className="px-4 pb-3">{failure}</div> : null}
            </>,
          )}
        </div>
      </>
    )
  }
  return (
    <ListLayout selection={selection} rail={false}>
      {grid(
        <GridTop>
          <ListHeader
            title={name}
            trail={trail}
            lines={
              <>
                <span>{line}</span>
                {from ? <span className="text-cap">{from}</span> : null}
              </>
            }
            actions={
              <div className="flex flex-wrap gap-2">
                <SelectButton selection={selection} disabled={empty} />
                <Button disabled={download.isPending || empty} onClick={() => download.mutate()}>
                  <DownloadIcon />
                  {download.isPending ? t('Preparing the download…') : t('Download the album')}
                </Button>
              </div>
            }
          />
          {failure}
        </GridTop>,
      )}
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
  const account = useChosenAccount()
  const accounts = account ? [account] : undefined
  const counts = useLibraryCounts(accounts)
  const selection = useGridSelection()
  const name = smartName(t, kind)
  const count = counts.data?.smart[kind]
  const source = listSource({ ...smartParams(kind), accounts })
  const back = account ? `/albums?account=${encodeURIComponent(account)}` : '/albums'
  usePageTitle(name)
  return (
    <ListLayout selection={selection} filter>
      <PhotoGrid
        source={source}
        label={name}
        selection={selection}
        top={
          <GridTop>
            <ListHeader
              title={name}
              trail={[{ to: back, label: t('Albums') }]}
              lines={count === undefined ? undefined : smartCount(t, kind, count)}
              filter
              actions={<SelectButton selection={selection} disabled={!count} />}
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
  const accounts = useAccountMap()
  const selection = useGridSelection()
  const name = library.name ?? t('iCloud Shared Library')
  const from = library.accountIds.map((id) => accounts.get(id)).filter((a) => a !== undefined)
  const source = listSource({ library: library.id })
  usePageTitle(name)
  return (
    <ListLayout selection={selection}>
      <PhotoGrid
        source={source}
        label={name}
        selection={selection}
        top={
          <GridTop>
            <ListHeader
              title={name}
              trail={[{ to: '/albums', label: t('Albums') }]}
              actions={<SelectButton selection={selection} disabled={library.count === 0} />}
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
                    <span className="text-cap">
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
