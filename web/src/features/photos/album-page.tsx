import { useTranslation } from 'react-i18next'
import { useParams } from 'react-router'

import { useAlbums, useLibraryCounts } from '@/api/albums'
import { errorMessage } from '@/api/errors'
import type { AlbumSummary, SharedLibrarySummary, SmartAlbumKind } from '@/api/types'
import {
  AlbumIcon,
  CalendarIcon,
  ChevronsUpDownIcon,
  DownloadIcon,
  FolderIcon,
} from '@/components/icons/icons'
import { AccountFilterButton, AccountFilterMenu } from '@/components/shell/account-filter'
import { PhoneTopRight } from '@/components/shell/library-shell'
import { PageBody } from '@/components/shell/page'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { EmptyState } from '@/components/ui/states'
import { useGridSelection } from '@/features/library/grid/selection'
import { PhotoGrid } from '@/features/library/photo-grid'
import { listSource } from '@/features/library/list-source'
import { joinNames } from '@/i18n/labels'
import { formatDay, formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'

import { AlbumGrid, AlbumsAndFolders } from './album-grid'
import { AccountMark } from './album-parts'
import { albumTree, ancestorsOf, childrenOf, type AlbumTree } from './album-tree'
import { AlbumToolbar, GlassDivider, PhoneBack, TileSizes } from './album-toolbar'
import { archiveLimit, TooBig, useDownloadAll, useTileSize, useWhatItHolds } from './album-hooks'
import { AlbumHeader, Fact, Loading, LoadError, NotFound } from './album-view-parts'
import { GridTop, ListLayout, SelectButton } from './list-chrome'
import { isSmartKind, smartCount, smartName, smartParams } from './smart-albums'
import { useAccountMap, useChosenAccount } from './use-account-map'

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
