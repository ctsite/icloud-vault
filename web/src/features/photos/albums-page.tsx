import { useQuery } from '@tanstack/react-query'
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { useAlbums, useLibraryCounts, usePeople } from '@/api/albums'
import { errorMessage } from '@/api/errors'
import { libraryApi, libraryKeys } from '@/api/library'
import { useTrashDays } from '@/api/trash'
import { useAccounts } from '@/api/queries'
import { useSharedAlbums } from '@/api/shared-albums'
import type { SharedAlbum, SharedLibrarySummary } from '@/api/types'
import { HeartIcon, HistoryIcon, LockIcon, TrashIcon } from '@/components/icons/icons'
import { AccountFilterButton, AccountFilterMenu } from '@/components/shell/account-filter'
import { PageBody, PageHeader, TopBar } from '@/components/shell/page'
import { AvatarStack } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { ErrorState, Skeleton } from '@/components/ui/states'
import { listSource } from '@/features/library/list-source'
import { joinNames } from '@/i18n/labels'
import { formatDay, formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

import { AlbumGrid, AlbumsAndFolders, tileGrid } from './album-grid'
import { AccountMark, CoverImage } from './album-parts'
import { albumTree, childrenOf, topCounts, type AlbumTree } from './album-tree'
import { albumsPageState } from './albums-state'
import { LibraryEmpty } from './library-empty'
import { PersonFace } from './person-face'
import { AccountMarks, UnsharedMark } from './shared-parts'
import { accountNames, albumFrom, sharedAlbumHref } from './shared-text'
import { mediaTypeAlbums, smartCount, smartIcon, smartName } from './smart-albums'
import { filterAccounts } from './timeline-filter'
import { useAccountMap, useChosenAccount } from './use-account-map'

/**
 * Albums: iCloud's albums and folders in iCloud's order, the shared
 * library, the media types, the people named in iCloud and the other views
 * (favourites, hidden, what left iCloud, the trash). The structure follows
 * iCloud; nothing is made here.
 *
 * Only what exists is shown: without albums of one's own, the page says so
 * once, in a line under its title, and leads with the media types and the
 * other views; without a shared library there is no such section; and with
 * nothing at all yet (no account, or nothing synced) the page is one empty
 * state instead of a stack of empty sections.
 */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const account = useChosenAccount()
  const accounts = account ? [account] : undefined
  const albums = useAlbums(accounts)
  const shared = useSharedAlbums(accounts)
  const counts = useLibraryCounts(accounts)
  const accountList = useAccounts()
  const visible = filterAccounts(accountList.data?.items ?? [])
  const tree = albums.data ? albumTree(albums.data.albums) : null
  const state = albumsPageState({
    accounts: accountList.isSuccess ? visible.length : undefined,
    albums: tree ? childrenOf(tree, null).length : undefined,
    sharedLibraries: albums.data?.sharedLibraries.length,
    sharedAlbums: shared.data?.items.length,
    counts: counts.data,
  })
  const noAccounts = state === 'no-accounts'
  const nothingYet = noAccounts || state === 'nothing-yet'
  const noAlbums = state === 'no-albums'
  return (
    <>
      {desktop ? (
        <TopBar>
          <AccountFilterMenu />
        </TopBar>
      ) : null}
      <PageBody className="md:max-w-[1280px] md:gap-10 md:pb-16">
        <PageHeader
          title={t('Albums')}
          description={
            nothingYet ? undefined : (
              <span className="block max-w-[640px]">
                {noAlbums
                  ? t(
                      "No albums yet. Albums are made in the Photos app on your Apple devices and show up here after the next sync; Vault for iCloud doesn't make them.",
                    )
                  : t(
                      'Albums and folders come from iCloud, in the same order and with the same covers. Photos deleted in iCloud stay in the albums they were in. To add or change an album, do it in iCloud; it shows up here after the next sync.',
                    )}
              </span>
            )
          }
          actions={desktop || nothingYet ? undefined : <AccountFilterButton />}
        />
        {albums.isError ? (
          <ErrorState
            as="h2"
            title={t("The albums couldn't be loaded")}
            action={<Button onClick={() => void albums.refetch()}>{t('Try again')}</Button>}
          >
            {errorMessage(t, albums.error)}
          </ErrorState>
        ) : nothingYet ? (
          <LibraryEmpty noAccounts={noAccounts} />
        ) : (
          <>
            {noAlbums ? null : <MyAlbums tree={tree} />}
            {albums.data?.sharedLibraries.length ? (
              <SharedLibraries libraries={albums.data.sharedLibraries} />
            ) : null}
            {shared.data?.items.length ? <SharedAlbums albums={shared.data.items} /> : null}
            <MediaTypes accounts={accounts} account={account} />
            <People accounts={accounts} />
            <Other accounts={accounts} account={account} />
          </>
        )}
      </PageBody>
    </>
  )
}

function Section({
  id,
  title,
  meta,
  children,
}: {
  id: string
  title: string
  meta?: ReactNode
  children: ReactNode
}) {
  return (
    <section aria-labelledby={id} className="flex flex-col gap-4">
      <div className="flex flex-wrap items-baseline gap-x-2.5 gap-y-1">
        <h2 id={id} className="text-lg">
          {title}
        </h2>
        {meta ? <span className="text-sm text-muted-foreground">{meta}</span> : null}
      </div>
      {children}
    </section>
  )
}

function MyAlbums({ tree }: { tree: AlbumTree | null }) {
  const { t } = useTranslation()
  if (!tree) {
    return (
      <Section id="albums-mine" title={t('My albums')}>
        <div className={tileGrid} aria-busy="true">
          {Array.from({ length: 6 }, (_, i) => (
            // An album as it will be: the cover, its name and its count.
            <div key={i} className="flex min-w-0 flex-col gap-2.5">
              <Skeleton className="aspect-square rounded-xl" />
              <div className="flex flex-col gap-0.5">
                <div className="flex h-[22px] items-center">
                  <Skeleton className="h-3.5 w-3/4 rounded-full" />
                </div>
                <div className="flex h-5 items-center">
                  <Skeleton className="h-3 w-1/2 rounded-full" />
                </div>
              </div>
            </div>
          ))}
        </div>
      </Section>
    )
  }
  const top = childrenOf(tree, null)
  const { albums, folders } = topCounts(tree)
  return (
    <Section
      id="albums-mine"
      title={t('My albums')}
      meta={<AlbumsAndFolders albums={albums} folders={folders} />}
    >
      <AlbumGrid tree={tree} albums={top} />
    </Section>
  )
}

function SharedLibraries({ libraries }: { libraries: readonly SharedLibrarySummary[] }) {
  const { t, i18n } = useTranslation()
  const accounts = useAccountMap()
  return (
    <Section id="albums-shared" title={t('Shared library')}>
      <ul className="flex flex-col gap-3">
        {libraries.map((library) => {
          const from = library.accountIds
            .map((id) => accounts.get(id))
            .filter((a) => a !== undefined)
          return (
            <li key={library.id}>
              <Link
                to={`/albums/shared/${encodeURIComponent(library.id)}`}
                className="flex flex-wrap items-center gap-5 rounded-xl border border-border bg-card p-4 hover:bg-muted"
              >
                <span className="grid min-w-0 flex-[1_1_420px] grid-cols-5 gap-[3px] overflow-hidden rounded-lg">
                  {[0, 1, 2, 3, 4].map((i) => (
                    <CoverImage
                      key={i}
                      cover={library.covers[i]}
                      sizes="(min-width: 768px) 130px, 20vw"
                      className="aspect-square"
                    />
                  ))}
                </span>
                <span className="flex min-w-0 flex-[1_1_260px] flex-col gap-1.5">
                  <span className="text-md">{library.name ?? t('iCloud Shared Library')}</span>
                  <span className="text-sm text-muted-foreground">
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
                    <span className="flex items-center gap-2 text-cap text-muted-foreground">
                      <AvatarStack>
                        {from.map((account) => (
                          <AccountMark
                            key={account.id}
                            account={account}
                            className="size-6 text-[11px]"
                          />
                        ))}
                      </AvatarStack>
                      {t('From {accounts}', {
                        accounts: joinNames(
                          i18n.language,
                          from.map((a) => a.name),
                        ),
                      })}
                    </span>
                  ) : null}
                </span>
              </Link>
            </li>
          )
        })}
      </ul>
    </Section>
  )
}

/**
 * iCloud's shared albums: one card for each album, whatever number of the
 * person's accounts have it (their avatars overlap, and a line says how
 * many), newest addition first. An album no copy of which is shared now
 * has a mark on its cover. Nothing when there are none.
 */
function SharedAlbums({ albums }: { albums: readonly SharedAlbum[] }) {
  const { t, i18n } = useTranslation()
  const accounts = useAccountMap()
  return (
    <Section
      id="albums-shared-albums"
      title={t('Shared albums')}
      meta={
        <span className="flex flex-wrap gap-x-2.5">
          <span className="tabular-nums">
            {t('{n} shared albums', {
              count: albums.length,
              n: formatNumber(albums.length),
              defaultValue_one: '{n} shared album',
            })}
          </span>
          <span>
            {t(
              "Other people's, and those shared from these accounts; their photos are not in the timeline",
            )}
          </span>
        </span>
      }
    >
      <ul className={tileGrid}>
        {albums.map((album) => {
          const from = album.copies
            .map((copy) => accounts.get(copy.accountId))
            .filter((a) => a !== undefined)
          const name = album.name ?? t('Untitled album')
          return (
            <li key={album.id} className="min-w-0">
              <Link
                to={sharedAlbumHref(album.id)}
                className="group flex min-w-0 flex-col gap-2.5 rounded-xl"
              >
                <span className="relative block">
                  <CoverImage
                    cover={album.covers[0]}
                    sizes="(min-width: 768px) 220px, 50vw"
                    className="aspect-square rounded-xl"
                  />
                  {album.notSharedSince ? <UnsharedMark /> : null}
                </span>
                <span className="flex min-w-0 flex-col gap-0.5 px-0.5">
                  <span className="truncate text-sm font-semibold group-hover:underline">
                    {name}
                  </span>
                  <span className="flex min-w-0 items-center gap-1.5 text-cap text-muted-foreground">
                    <AccountMarks accounts={from} />
                    <span className="truncate">{albumFrom(t, album)}</span>
                    {from.length ? (
                      <span className="sr-only">
                        {t('({accounts})', { accounts: accountNames(i18n.language, from) })}
                      </span>
                    ) : null}
                  </span>
                  <span className="truncate text-cap text-muted-foreground tabular-nums">
                    {album.lastAddedAt
                      ? t('{n} items, newest added {date}', {
                          count: album.count,
                          n: formatNumber(album.count),
                          date: formatDay(album.lastAddedAt, i18n.language),
                          defaultValue_one: '{n} item, newest added {date}',
                        })
                      : t('{n} items', {
                          count: album.count,
                          n: formatNumber(album.count),
                          defaultValue_one: '{n} item',
                        })}
                  </span>
                  {from.length > 1 ? (
                    <span className="truncate text-cap text-muted-foreground">
                      {t('In {n} iCloud accounts', { n: formatNumber(from.length) })}
                    </span>
                  ) : null}
                </span>
              </Link>
            </li>
          )
        })}
      </ul>
    </Section>
  )
}

const cardClass = 'flex items-center rounded-xl border border-border bg-card hover:bg-muted'

/**
 * The people named in iCloud (on the owner's devices), with their faces from
 * iCloud; each opens the photos showing them. Nothing when nobody is named.
 */
function People({ accounts }: { accounts?: string[] }) {
  const { t } = useTranslation()
  const people = usePeople(accounts).data?.people ?? []
  if (people.length === 0) return null
  return (
    <Section id="albums-people" title={t('People')} meta={t('From iCloud')}>
      <ul className="grid grid-cols-2 gap-3 md:grid-cols-[repeat(auto-fill,minmax(min(220px,100%),1fr))]">
        {people.map((person) => (
          <li key={person.id} className="min-w-0">
            <Link
              to={`/search?person=${encodeURIComponent(person.id)}`}
              className={cn(cardClass, 'min-h-16 gap-3 py-3 pr-4 pl-3 max-md:gap-2.5 max-md:pr-3')}
            >
              <PersonFace person={person} size="lg" className="size-10" />
              <span className="flex min-w-0 flex-col">
                <span className="truncate text-sm font-semibold">{person.name}</span>
                <span className="truncate text-cap text-muted-foreground">
                  {t('{n} items', {
                    count: person.count,
                    n: formatNumber(person.count),
                    defaultValue_one: '{n} item',
                  })}
                </span>
              </span>
            </Link>
          </li>
        ))}
      </ul>
    </Section>
  )
}

function MediaTypes({ accounts, account }: { accounts?: string[]; account: string | null }) {
  const { t } = useTranslation()
  const counts = useLibraryCounts(accounts)
  const query = account ? `?account=${encodeURIComponent(account)}` : ''
  // RAW only when there is any: most libraries have none.
  const kinds = mediaTypeAlbums.filter(
    (kind) => kind !== 'raw' || (counts.data?.smart.raw ?? 0) > 0,
  )
  return (
    <Section id="albums-types" title={t('Media types')}>
      <ul className="grid grid-cols-2 gap-3 md:grid-cols-[repeat(auto-fill,minmax(min(220px,100%),1fr))]">
        {kinds.map((kind) => {
          const Icon = smartIcon(kind)
          const count = counts.data?.smart[kind]
          return (
            <li key={kind} className="min-w-0">
              <Link
                to={`/albums/smart/${kind}${query}`}
                className={cn(
                  cardClass,
                  'min-h-16 gap-3 py-3 pr-4 pl-3 max-md:gap-2.5 max-md:pr-3',
                )}
              >
                <span className="grid size-10 shrink-0 place-items-center rounded-[10px] bg-muted text-foreground">
                  <Icon />
                </span>
                <span className="flex min-w-0 flex-col">
                  <span className="truncate text-sm font-semibold">{smartName(t, kind)}</span>
                  <span className="truncate text-cap text-muted-foreground">
                    {count === undefined ? ' ' : smartCount(t, kind, count)}
                  </span>
                </span>
              </Link>
            </li>
          )
        })}
      </ul>
    </Section>
  )
}

function Other({ accounts, account }: { accounts?: string[]; account: string | null }) {
  const { t } = useTranslation()
  const counts = useLibraryCounts(accounts)
  const query = account ? `?account=${encodeURIComponent(account)}` : ''
  const favourites = listSource({ favorite: true, accounts })
  const cover = useQuery({
    queryKey: [...libraryKeys.pages(favourites), 'cover'],
    queryFn: ({ signal }) => libraryApi.page(favourites, {}, 1, { signal }),
  }).data?.items[0]
  const favouriteCount = counts.data?.smart.favorites
  const trashCount = counts.data?.trash
  const trashDays = useTrashDays()
  return (
    <Section id="albums-other" title={t('Other')}>
      <ul className="grid gap-3 md:grid-cols-[repeat(auto-fill,minmax(min(300px,100%),1fr))]">
        <OtherCard
          to={`/albums/smart/favorites${query}`}
          picture={
            <CoverImage
              cover={cover ? { id: cover.id, thumb: cover.thumb, color: cover.color } : null}
              sizes="72px"
              className="size-[72px] shrink-0 rounded-[10px]"
            />
          }
          title={
            <>
              <HeartIcon size={16} />
              {t('Favourites')}
            </>
          }
          detail={
            favouriteCount === undefined
              ? ' '
              : t('{n} items, in step with the marks in iCloud', {
                  count: favouriteCount,
                  n: formatNumber(favouriteCount),
                  defaultValue_one: '{n} item, in step with the mark in iCloud',
                })
          }
        />
        <OtherCard
          to="/hidden"
          picture={
            <OtherIcon>
              <LockIcon size={28} />
            </OtherIcon>
          }
          title={t('Hidden')}
          detail={t('Enter your password again to see them')}
        />
        <OtherCard
          to="/left-icloud"
          picture={
            <OtherIcon>
              <HistoryIcon size={28} />
            </OtherIcon>
          }
          title={t('Recently deleted in iCloud')}
          detail={t(
            'Photos deleted in iCloud in the last 30 days that are still in the vault, to look at when you want to tidy up',
          )}
        />
        <OtherCard
          to="/trash"
          picture={
            <OtherIcon>
              <TrashIcon size={28} />
            </OtherIcon>
          }
          title={t('Trash')}
          detail={
            trashCount === undefined
              ? ' '
              : t(
                  '{n} items, kept {days} days after removal from the vault; they can be restored',
                  {
                    count: trashCount,
                    n: formatNumber(trashCount),
                    days: trashDays,
                    defaultValue_one:
                      '{n} item, kept {days} days after removal from the vault; it can be restored',
                  },
                )
          }
        />
      </ul>
    </Section>
  )
}

function OtherIcon({ children }: { children: ReactNode }) {
  return (
    <span className="grid size-[72px] shrink-0 place-items-center rounded-[10px] bg-muted text-muted-foreground">
      {children}
    </span>
  )
}

function OtherCard({
  to,
  picture,
  title,
  detail,
}: {
  to: string
  picture: ReactNode
  title: ReactNode
  detail: ReactNode
}) {
  return (
    <li className="min-w-0">
      <Link to={to} className={cn(cardClass, 'h-full gap-4 p-3')}>
        {picture}
        <span className="flex min-w-0 flex-col gap-0.5">
          <span className="flex items-center gap-1.5 text-sm font-semibold">{title}</span>
          <span className="text-cap text-muted-foreground">{detail}</span>
        </span>
      </Link>
    </li>
  )
}
