import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useSearchParams } from 'react-router'

import { useAlbums, useSearchOptions } from '@/api/albums'
import { useBuckets } from '@/api/library'
import { useAccounts, useCurrentUser } from '@/api/queries'
import type { AccountSummary } from '@/api/types'
import { ClockIcon, CloseIcon, SearchIcon } from '@/components/icons/icons'
import { TopSearch } from '@/components/shell/library-shell'
import { usePageTitle } from '@/components/shell/page-title'
import { Button } from '@/components/ui/button'
import { Chip } from '@/components/ui/chip'
import { Sheet, SheetContent, SheetTitle } from '@/components/ui/sheet'
import { EmptyState } from '@/components/ui/states'
import { useGridSelection, type GridSelection } from '@/features/library/grid/selection'
import { PhotoGrid } from '@/features/library/photo-grid'
import { LibraryActions, SelectionBar } from '@/features/library/selection-bar'
import { joinNames } from '@/i18n/labels'
import { formatNumber } from '@/lib/format'
import { useIsDesktop, useMediaQuery } from '@/lib/hooks'
import { cn } from '@/lib/utils'

import { SelectButton } from './list-chrome'
import { forgetSearches, recentSearches, rememberSearch } from './recent-searches'
import { SearchBox } from './search-box'
import { SearchFilters } from './search-filters'
import { mediaName, recentLabel } from './search-options'
import {
  emptySearch,
  filterCount,
  isSearching,
  readSearch,
  searchSource,
  writeSearch,
  type SearchState,
} from './search-state'

/**
 * Search: words and filters, kept in the address so the viewer, reloads
 * and back keep them. Results open the viewer within the results. Recent
 * searches are kept by this browser for this user.
 */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  // The filters sit beside the results where both fit; narrower screens open them in a sheet.
  const wide = useMediaQuery('(min-width: 1024px)')
  const user = useCurrentUser()
  const accounts = useAccounts().data?.items.filter((a) => a.status !== 'disabled') ?? []
  const [params, setParams] = useSearchParams()
  const state = useMemo(() => readSearch(params), [params])
  const [recent, setRecent] = useState(() => recentSearches(user.id))
  const [sheet, setSheet] = useState(false)
  const selection = useGridSelection()
  usePageTitle(t('Search'))
  // Another search: start choosing again.
  const key = writeSearch(state).toString()
  const [selectionFor, setSelectionFor] = useState(key)
  if (selectionFor !== key) {
    setSelectionFor(key)
    selection.exit()
  }

  /** Filters change the search in place; a new search is a new step in the history. */
  const update = (next: SearchState) => setParams(writeSearch(next), { replace: true })
  const search = (next: SearchState) => {
    setParams(writeSearch(next))
    rememberSearch(user.id, next)
    setRecent(recentSearches(user.id))
  }
  const filters = filterCount(state)

  return (
    <>
      {selection.active ? (
        <SelectionBar selection={selection} actions={<LibraryActions selection={selection} />} />
      ) : null}
      <div className="flex flex-col gap-2.5 px-4 pt-1 pb-3 md:px-5 md:pb-2">
        <h1 className="text-xl md:sr-only">{t('Search')}</h1>
        {desktop ? (
          <TopSearch>
            <SearchBox state={state} recent={recent} onSearch={search} capsule />
          </TopSearch>
        ) : (
          <SearchBox state={state} recent={recent} onSearch={search} />
        )}
      </div>
      <div className="flex flex-wrap items-start">
        {wide ? (
          <SearchFilters
            state={state}
            accounts={accounts}
            onChange={update}
            className="max-w-full flex-[1_1_260px] border-r border-border pt-6 pr-6 pb-10 pl-8"
          />
        ) : null}
        <div
          className={cn(
            'flex min-w-0 flex-[999_1_480px] flex-col gap-4 px-4 pt-5 pb-8 md:pt-6 md:pr-8 md:pb-12 md:pl-6',
            selection.active && 'max-md:pb-[132px]',
          )}
        >
          {wide ? null : (
            <div className="flex items-center gap-2">
              <Button onClick={() => setSheet(true)} className="h-11">
                {filters ? t('Filters ({n})', { n: formatNumber(filters) }) : t('Filters')}
              </Button>
            </div>
          )}
          {isSearching(state) ? (
            <Results state={state} accounts={accounts} onChange={update} selection={selection} />
          ) : (
            <Start
              recent={recent}
              onForget={() => {
                forgetSearches(user.id)
                setRecent([])
              }}
              onPick={(query) => {
                rememberSearch(user.id, readSearch(new URLSearchParams(query)))
                setRecent(recentSearches(user.id))
              }}
            />
          )}
        </div>
      </div>
      {wide ? null : (
        <Sheet open={sheet} onOpenChange={setSheet}>
          <SheetContent aria-describedby={undefined}>
            <SheetTitle className="sr-only">{t('Filters')}</SheetTitle>
            <SearchFilters
              state={state}
              accounts={accounts}
              onChange={update}
              className="px-5 pt-3 pb-4"
            />
            <div className="px-5">
              <Button variant="primary" size="lg" block onClick={() => setSheet(false)}>
                {t('Show results')}
              </Button>
            </div>
          </SheetContent>
        </Sheet>
      )}
    </>
  )
}

/** Before searching: what search covers, and the recent searches. */
function Start({
  recent,
  onForget,
  onPick,
}: {
  recent: ReturnType<typeof recentSearches>
  onForget: () => void
  onPick: (query: string) => void
}) {
  const { t } = useTranslation()
  return (
    <div className="flex flex-col gap-6">
      <EmptyState icon={<SearchIcon />} title={t('Search your photos')} as="h2">
        {t(
          'Type words from a title, a keyword, a place, a file name or an album, or choose filters.',
        )}
      </EmptyState>
      {recent.length ? (
        <section aria-labelledby="search-recent" className="flex flex-col gap-2">
          <div className="flex items-center justify-between gap-3">
            <h2 id="search-recent" className="text-md">
              {t('Recent searches')}
            </h2>
            <Button variant="ghost" size="sm" onClick={onForget}>
              {t('Clear recent searches')}
            </Button>
          </div>
          <ul className="overflow-hidden rounded-xl border border-border bg-card">
            {recent.map((entry) => {
              const { text, detail } = recentLabel(t, entry.query)
              return (
                <li key={entry.query} className="[&+&]:border-t [&+&]:border-border">
                  <Link
                    to={{ search: entry.query }}
                    onClick={() => onPick(entry.query)}
                    className="flex min-h-12 items-center gap-3 px-4 py-2 hover:bg-muted"
                  >
                    <ClockIcon size={18} className="shrink-0 text-muted-foreground" />
                    <span className="min-w-0 flex-1 truncate text-sm">{text}</span>
                    {detail ? (
                      <span className="shrink-0 text-cap text-muted-foreground">{detail}</span>
                    ) : null}
                  </Link>
                </li>
              )
            })}
          </ul>
        </section>
      ) : null}
    </div>
  )
}

function dayText(day: string, language: string): string {
  return new Intl.DateTimeFormat(language, {
    year: 'numeric',
    month: '2-digit',
    day: '2-digit',
  }).format(new Date(`${day}T12:00:00`))
}

/** The applied filters as removable chips. */
function useChips(
  state: SearchState,
  accounts: readonly AccountSummary[],
): { key: string; text: string; clear: Partial<SearchState> }[] {
  const { t, i18n } = useTranslation()
  const scope = state.accounts.length ? state.accounts : undefined
  const albums = useAlbums(scope).data?.albums
  const sources = useSearchOptions(scope).data?.sources
  const chips: { key: string; text: string; clear: Partial<SearchState> }[] = []
  const language = i18n.language
  if (state.from && state.to) {
    chips.push({
      key: 'dates',
      text: t('{from} – {to}', {
        from: dayText(state.from, language),
        to: dayText(state.to, language),
      }),
      clear: { from: '', to: '' },
    })
  } else if (state.from) {
    chips.push({
      key: 'dates',
      text: t('From {date}', { date: dayText(state.from, language) }),
      clear: { from: '' },
    })
  } else if (state.to) {
    chips.push({
      key: 'dates',
      text: t('Until {date}', { date: dayText(state.to, language) }),
      clear: { to: '' },
    })
  }
  if (state.media.length) {
    chips.push({
      key: 'media',
      text: joinNames(
        language,
        state.media.map((m) => mediaName(t, m)),
      ),
      clear: { media: [] },
    })
  }
  if (state.accounts.length) {
    const only =
      state.accounts.length === 1 ? accounts.find((a) => a.id === state.accounts[0]) : undefined
    chips.push({
      key: 'accounts',
      text: only
        ? only.name
        : t('{n} iCloud accounts', {
            count: state.accounts.length,
            n: formatNumber(state.accounts.length),
            defaultValue_one: '{n} iCloud account',
          }),
      clear: { accounts: [] },
    })
  }
  if (state.favorite)
    chips.push({ key: 'favorite', text: t('Only favourites'), clear: { favorite: false } })
  if (state.location === 'with') {
    chips.push({ key: 'location', text: t('With a location'), clear: { location: 'any' } })
  }
  if (state.location === 'without') {
    chips.push({ key: 'location', text: t('Without a location'), clear: { location: 'any' } })
  }
  if (state.place) {
    chips.push({
      key: 'place',
      text: t('Place: {place}', { place: state.place }),
      clear: { place: '' },
    })
  }
  if (state.storage === 'vault') {
    chips.push({ key: 'storage', text: t('Only in the vault'), clear: { storage: 'all' } })
  }
  if (state.storage === 'icloud') {
    chips.push({ key: 'storage', text: t('Also in iCloud'), clear: { storage: 'all' } })
  }
  if (state.camera) chips.push({ key: 'camera', text: state.camera, clear: { camera: '' } })
  if (state.album) {
    const album = albums?.find((a) => a.id === state.album)
    chips.push({
      key: 'album',
      text: t('Album: {name}', { name: album?.name ?? t('Untitled album') }),
      clear: { album: '' },
    })
  }
  if (state.source) {
    const source = sources?.find((s) => s.namespace === state.source)
    chips.push({ key: 'source', text: source?.name ?? state.source, clear: { source: '' } })
  }
  return chips
}

function Results({
  state,
  accounts,
  onChange,
  selection,
}: {
  state: SearchState
  accounts: readonly AccountSummary[]
  onChange: (next: SearchState) => void
  selection: GridSelection
}) {
  const { t } = useTranslation()
  const source = searchSource(state)
  const total = useBuckets(source, 'none').data?.total
  const chips = useChips(state, accounts)
  const n = total === undefined ? '…' : formatNumber(total)
  const count = total ?? 0
  const heading = state.q
    ? t('“{q}”: {n} items', { q: state.q, n, count, defaultValue_one: '“{q}”: {n} item' })
    : t('{n} items', { n, count, defaultValue_one: '{n} item' })
  return (
    <section aria-labelledby="search-results" className="flex flex-col gap-4">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <h2 id="search-results" className="text-md" aria-live="polite">
          {heading}
        </h2>
        {chips.length ? (
          <ul className="flex flex-wrap gap-1.5" aria-label={t('Filters in use')}>
            {chips.map((chip) => (
              <li key={chip.key}>
                <Chip
                  className="max-md:h-11"
                  aria-label={t('Remove filter: {filter}', { filter: chip.text })}
                  onClick={() => onChange({ ...state, ...chip.clear })}
                >
                  {chip.text}
                  <CloseIcon />
                </Chip>
              </li>
            ))}
          </ul>
        ) : null}
        <SelectButton selection={selection} disabled={!total} />
      </div>
      {state.q ? (
        <p className="text-cap text-muted-foreground">
          {t(
            'Matches titles, descriptions, keywords, file names, album names, places and labels written back by integrations',
          )}
        </p>
      ) : null}
      <div className="max-md:-mx-4">
        <PhotoGrid
          source={source}
          label={t('Search results')}
          grouping="none"
          selection={selection}
          empty={
            <EmptyState
              icon={<SearchIcon />}
              title={t('No results')}
              as="h3"
              className="max-md:mx-4"
              action={
                filterCount(state) ? (
                  <Button onClick={() => onChange({ ...emptySearch, q: state.q })}>
                    {t('Clear the filters')}
                  </Button>
                ) : undefined
              }
            >
              {state.q
                ? t(
                    'Nothing matches “{q}” with these filters. Try other words, or clear the filters.',
                    {
                      q: state.q,
                    },
                  )
                : t('No photos match these filters. Try others, or clear them.')}
            </EmptyState>
          }
        />
      </div>
    </section>
  )
}
