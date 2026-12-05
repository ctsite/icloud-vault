/**
 * Search in shared albums (docs/api/shared-albums.md, "Search"): their
 * photos are not the library's, so they are a part of their own, after the
 * photos: in "All" a strip with the albums they come from, and a tab of
 * their own with the full grid.
 */
import { useQueries } from '@tanstack/react-query'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { bucketsQuery, useBuckets } from '@/api/library'
import { useSharedAlbums } from '@/api/shared-albums'
import type { SharedAlbum } from '@/api/types'
import type { GridSelection } from '@/features/library/grid/selection'
import { PhotoGrid } from '@/features/library/photo-grid'
import { formatNumber } from '@/lib/format'

import { SelectButton } from './list-chrome'
import { PhotoStrip, ResultsPart } from './search-files'
import { sharedAlbumSearch, sharedSource, type SearchState } from './search-state'
import { AccountMarks } from './shared-parts'
import { sharedAlbumHref } from './shared-text'
import { useAccountMap } from './use-account-map'

/** At most this many albums are asked how many of their items match. */
const fromLimit = 24

/**
 * The albums the found items come from, with how many each has: one card
 * per album as in the album list, so an album in two accounts counts once.
 * The search's own answer does not say which album an item is in, so each
 * album is asked with the same search.
 */
function useFoundIn(state: SearchState, albums: readonly SharedAlbum[]) {
  const asked = albums.slice(0, fromLimit)
  const counts = useQueries({
    queries: asked.map((album) => bucketsQuery(sharedAlbumSearch(state, album.id), 'none')),
  })
  return asked.flatMap((album, i) => {
    const total = counts[i]?.data?.total ?? 0
    return total > 0 ? [{ album, total }] : []
  })
}

/** "From": each album the found items are in, with its accounts and its count. */
function FoundIn({ state }: { state: SearchState }) {
  const { t } = useTranslation()
  const accounts = useAccountMap()
  const albums = useSharedAlbums(state.accounts.length ? state.accounts : undefined).data?.items
  const found = useFoundIn(state, albums ?? [])
  if (!found.length) return null
  return (
    <div className="flex flex-wrap items-center gap-2">
      <span className="text-cap text-muted-foreground">{t('From', { context: 'albums' })}</span>
      {found.map(({ album, total }) => (
        <Link
          key={album.id}
          to={sharedAlbumHref(album.id)}
          className="inline-flex h-9 items-center gap-2 rounded-full border border-border bg-card pr-3.5 pl-1.5 text-sm font-semibold hover:bg-muted/60"
        >
          <AccountMarks
            accounts={album.copies.flatMap((copy) => accounts.get(copy.accountId) ?? [])}
            className="size-6 text-[11px]"
          />
          <span className="max-w-[16rem] truncate">{album.name ?? t('Untitled album')}</span>
          <span className="font-normal text-muted-foreground tabular-nums">
            {t('{n} items', { count: total, n: formatNumber(total), defaultValue_one: '{n} item' })}
          </span>
        </Link>
      ))}
    </div>
  )
}

/** The shared albums' part of "All": a strip, where they come from, and a way to all of them. */
export function SharedPart({
  state,
  count,
  onAll,
}: {
  state: SearchState
  count: number
  onAll: () => void
}) {
  const { t } = useTranslation()
  return (
    <section aria-labelledby="search-shared" className="flex flex-col gap-2">
      <ResultsPart
        id="search-shared"
        title={t('Shared albums')}
        count={count}
        note={t(
          'Photos not in the library; compares only album names, file names and who added them',
        )}
        onAll={onAll}
      />
      <FoundIn state={state} />
      <PhotoStrip source={sharedSource(state)} label={t('Photos in shared albums')} />
    </section>
  )
}

/** The "Shared albums" tab: every photo of shared albums that matches. */
export function SharedResults({
  state,
  selection,
}: {
  state: SearchState
  selection: GridSelection
}) {
  const { t } = useTranslation()
  const source = sharedSource(state)
  const total = useBuckets(source, 'none').data?.total
  const n = total === undefined ? '…' : formatNumber(total)
  const summary = t('{n} items match', {
    n,
    count: total ?? 0,
    defaultValue_one: '{n} item matches',
  })
  return (
    <section aria-labelledby="search-results" className="flex flex-col gap-3">
      <div className="flex flex-wrap items-end gap-x-4 gap-y-2">
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <h2 id="search-results" className="text-xl break-words">
            {state.q ? t('“{q}”', { q: state.q }) : t('Shared albums')}
          </h2>
          <p className="text-cap text-muted-foreground" aria-live="polite">
            {state.q
              ? t(
                  '{summary} in shared albums. Their photos are not in the library; compares only album names, file names and who added them.',
                  { summary },
                )
              : t('{summary} in shared albums.', { summary })}
          </p>
        </div>
        <SelectButton selection={selection} disabled={!total} />
      </div>
      <FoundIn state={state} />
      <div className="mt-1 max-md:-mx-4">
        <PhotoGrid
          source={source}
          label={t('Photos in shared albums')}
          grouping="none"
          selection={selection}
          empty={
            <p className="py-8 text-center text-sm text-muted-foreground">
              {t('Nothing in shared albums matches.')}
            </p>
          }
        />
      </div>
    </section>
  )
}
