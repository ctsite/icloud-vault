import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation, useNavigate, useSearchParams } from 'react-router'

import { useSuggestions } from '@/api/albums'
import { useBuckets } from '@/api/library'
import { useAccounts, useCurrentUser } from '@/api/queries'
import type { AccountSummary } from '@/api/types'
import { paths } from '@/app/paths'
import {
  AlbumIcon,
  ChevronRightIcon,
  ClockIcon,
  EyeOffIcon,
  IdCardIcon,
  MapPinIcon,
  SearchIcon,
  SyncIcon,
  TagIcon,
} from '@/components/icons/icons'
import { BelowTopBar, PhoneTopLeft, TopSearch } from '@/components/shell/library-shell'
import { usePageTitle } from '@/components/shell/page-title'
import { Button } from '@/components/ui/button'
import { Chip } from '@/components/ui/chip'
import { EmptyState } from '@/components/ui/states'
import { useGridSelection, type GridSelection } from '@/features/library/grid/selection'
import { PhotoGrid } from '@/features/library/photo-grid'
import { LibraryActions, SelectionBar } from '@/features/library/selection-bar'
import { joinNames } from '@/i18n/labels'
import { formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

import { SelectButton } from './list-chrome'
import { forgetSearches, recentSearches, rememberSearch } from './recent-searches'
import { SearchBox } from './search-box'
import { applyOption, recentLabel, suggestionGroups } from './search-options'
import { SearchPhoneToolbar } from './search-sheet'
import {
  emptySearch,
  filterCount,
  isSearching,
  readSearch,
  searchSource,
  writeSearch,
  type SearchState,
} from './search-state'
import { SearchToolbar } from './search-toolbar'
import { dateText, moreCount } from './search-words'

/**
 * Search: words and filters, kept in the address so the viewer, reloads
 * and back keep them. The filters are a toolbar under the top bar (a row
 * and a sheet on phones). Results open the viewer within the results.
 * Recent searches are kept by this browser for this user.
 */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const navigate = useNavigate()
  const location = useLocation()
  const user = useCurrentUser()
  const accounts = useAccounts().data?.items.filter((a) => a.status !== 'disabled') ?? []
  const [params, setParams] = useSearchParams()
  const state = useMemo(() => readSearch(params), [params])
  const [recent, setRecent] = useState(() => recentSearches(user.id))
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

  return (
    <>
      {selection.active ? (
        <SelectionBar selection={selection} actions={<LibraryActions selection={selection} />} />
      ) : null}
      <h1 className="sr-only">{t('Search')}</h1>
      {desktop ? (
        <TopSearch>
          <SearchBox state={state} recent={recent} onSearch={search} capsule />
        </TopSearch>
      ) : (
        <PhoneTopLeft>
          <div className="glass flex h-12 min-w-0 flex-1 items-center rounded-full">
            <SearchBox state={state} recent={recent} onSearch={search} capsule />
          </div>
          <Button
            variant="glass"
            className="h-12 shrink-0 px-4"
            onClick={() => {
              // Back where the search was opened from; the timeline when it was opened directly.
              if (location.key !== 'default') void navigate(-1)
              else void navigate(paths.timeline)
            }}
          >
            {t('Cancel')}
          </Button>
        </PhoneTopLeft>
      )}
      <BelowTopBar>
        {desktop ? (
          <SearchToolbar state={state} accounts={accounts} onChange={update} />
        ) : (
          <SearchPhoneToolbar state={state} accounts={accounts} onChange={update} />
        )}
      </BelowTopBar>
      <div
        className={cn(
          'flex min-w-0 flex-col gap-4 px-4 pt-3 pb-8 md:px-5 md:pt-4 md:pb-12',
          selection.active && 'max-md:pb-[132px]',
        )}
      >
        {isSearching(state) ? (
          <Results
            state={state}
            accounts={accounts}
            onChange={update}
            onSearch={search}
            selection={selection}
          />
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

/** What else the words could mean (albums, labels, places), as one-tap searches. */
function AlsoMatches({
  state,
  onSearch,
}: {
  state: SearchState
  onSearch: (next: SearchState) => void
}) {
  const { t } = useTranslation()
  const scope = state.accounts.length ? state.accounts : undefined
  const suggestions = useSuggestions(state.q, scope).data
  const words = state.q.trim().toLowerCase()
  const options = suggestionGroups(suggestions)
    .flatMap((g) => g.options)
    .filter((o) => {
      if (o.kind === 'album') return o.id !== state.album
      if (o.kind === 'place') return o.name !== state.place
      if (o.kind === 'label') return o.name.toLowerCase() !== words
      return false
    })
    .slice(0, 3)
  if (!options.length) return null
  return (
    <div className="flex flex-wrap items-center gap-2">
      <span className="text-cap text-muted-foreground">{t('Also matches')}</span>
      {options.map((option, i) => {
        const count =
          option.kind === 'album' || option.kind === 'place' || option.kind === 'label'
            ? formatNumber(option.count)
            : ''
        const text =
          option.kind === 'album'
            ? t('Album “{name}”', { name: option.name ?? t('Untitled album') })
            : option.kind === 'place'
              ? t('Place “{name}”', { name: option.name })
              : option.kind === 'label'
                ? t('Label “{name}”', { name: option.name })
                : ''
        return (
          <Chip key={i} size="lg" onClick={() => onSearch(applyOption(state, option))}>
            {option.kind === 'album' ? (
              <AlbumIcon />
            ) : option.kind === 'place' ? (
              <MapPinIcon />
            ) : (
              <TagIcon />
            )}
            {text}
            <span className="text-muted-foreground tabular-nums">{count}</span>
          </Chip>
        )
      })}
    </div>
  )
}

function Results({
  state,
  accounts,
  onChange,
  onSearch,
  selection,
}: {
  state: SearchState
  accounts: readonly AccountSummary[]
  onChange: (next: SearchState) => void
  onSearch: (next: SearchState) => void
  selection: GridSelection
}) {
  const { t } = useTranslation()
  const source = searchSource(state)
  const total = useBuckets(source, 'none').data?.total
  const n = total === undefined ? '…' : formatNumber(total)
  const count = total ?? 0
  const heading = state.q ? t('“{q}”', { q: state.q }) : t('Filtered photos')
  const summary = t('{n} items match', { n, count, defaultValue_one: '{n} item matches' })
  return (
    <section aria-labelledby="search-results" className="flex flex-col gap-3">
      <div className={cn('flex flex-wrap items-end gap-x-4 gap-y-2', total === 0 && 'sr-only')}>
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <h2 id="search-results" className="text-xl break-words">
            {heading}
          </h2>
          <p id="search-summary" className="text-cap text-muted-foreground" aria-live="polite">
            {state.q
              ? t(
                  '{summary}. Compares titles, descriptions, keywords, file names, albums, places and labels written back by integrations.',
                  { summary },
                )
              : t('{summary}.', { summary })}
          </p>
        </div>
        <SelectButton selection={selection} disabled={!total} />
      </div>
      {state.q && total !== 0 ? <AlsoMatches state={state} onSearch={onSearch} /> : null}
      <div className="mt-1 max-md:-mx-4">
        <PhotoGrid
          source={source}
          label={t('Search results')}
          grouping="none"
          selection={selection}
          empty={<NothingFound state={state} accounts={accounts} onChange={onChange} />}
        />
      </div>
    </section>
  )
}

/** One way to widen a search that found nothing: what it drops, and how many it would find. */
function useWider(state: SearchState, accounts: readonly AccountSummary[]) {
  const { t, i18n } = useTranslation()
  const ways: { key: string; label: (n: string) => string; next: SearchState }[] = []
  const date = dateText(t, state, i18n.language)
  if (date) {
    ways.push({
      key: 'date',
      label: (n) => t('Without the date, {n}', { n }),
      next: { ...state, from: '', to: '' },
    })
  }
  if (state.media.length) {
    ways.push({
      key: 'media',
      label: (n) => t('Without the type, {n}', { n }),
      next: { ...state, media: [] },
    })
  }
  if (state.accounts.length && accounts.length > 1) {
    ways.push({
      key: 'accounts',
      label: (n) => t('In every iCloud account, {n}', { n }),
      next: { ...state, accounts: [] },
    })
  }
  if (moreCount(state) || state.place || state.album) {
    ways.push({
      key: 'more',
      label: (n) => t('Without the other filters, {n}', { n }),
      next: {
        ...state,
        favorite: false,
        location: 'any',
        storage: 'all',
        camera: '',
        source: '',
        place: '',
        album: '',
      },
    })
  }
  return ways.slice(0, 3)
}

function WiderButton({
  label,
  next,
  onChange,
}: {
  label: (n: string) => string
  next: SearchState
  onChange: (next: SearchState) => void
}) {
  const { t } = useTranslation()
  const total = useBuckets(searchSource(next), 'none').data?.total
  if (!total) return null
  return (
    <Button onClick={() => onChange(next)}>
      {label(
        t('{n} items', { count: total, n: formatNumber(total), defaultValue_one: '{n} item' }),
      )}
    </Button>
  )
}

/**
 * Nothing found: what was looked for and where, ways to widen the search
 * with how many each would find, and why something may be missing (hidden
 * photos, accounts still in their first sync, accounts one does not see).
 */
function NothingFound({
  state,
  accounts,
  onChange,
}: {
  state: SearchState
  accounts: readonly AccountSummary[]
  onChange: (next: SearchState) => void
}) {
  const { t, i18n } = useTranslation()
  const wider = useWider(state, accounts)
  const filters = filterCount(state)
  const date = dateText(t, state, i18n.language)
  const firstSync = accounts.filter((a) => a.lastSuccessAt === null && a.sync !== null)
  return (
    <div className="mx-auto flex max-w-[640px] flex-col items-center gap-5 px-4 py-10 text-center">
      <span className="grid size-12 place-items-center rounded-[14px] bg-muted [&>svg]:size-6">
        <SearchIcon />
      </span>
      <div className="flex flex-col gap-2">
        <h3 className="text-md">
          {state.q
            ? t('No photos or videos match “{q}”', { q: state.q })
            : t('No photos or videos match these filters')}
        </h3>
        <p className="text-cap text-muted-foreground">
          {state.q
            ? date
              ? t(
                  'Titles, descriptions, keywords, file names, albums, places and labels from integrations were compared; nothing matches in {range}.',
                  { range: date },
                )
              : t(
                  'Titles, descriptions, keywords, file names, albums, places and labels from integrations were compared.',
                )
            : t('Try other filters, or fewer of them.')}
        </p>
      </div>
      {wider.length || filters ? (
        <div className="flex flex-wrap justify-center gap-2">
          {wider.map((way) => (
            <WiderButton key={way.key} label={way.label} next={way.next} onChange={onChange} />
          ))}
          {filters ? (
            <Button variant="ghost" onClick={() => onChange({ ...emptySearch, q: state.q })}>
              {t('Clear all filters')}
            </Button>
          ) : null}
        </div>
      ) : null}
      <ul className="m-0 flex w-full list-none flex-col overflow-hidden rounded-2xl border border-border bg-card p-0 text-left [&>li+li]:border-t [&>li+li]:border-border">
        <li className="flex items-start gap-3 px-4 py-3">
          <EyeOffIcon size={18} className="mt-0.5 shrink-0 text-muted-foreground" />
          <span className="flex min-w-0 flex-1 flex-col gap-0.5">
            <span className="text-sm font-semibold">
              {t('Hidden photos are not in search results')}
            </span>
            <span className="text-cap text-muted-foreground">
              {t(
                'To find them, open Hidden in Albums and enter your password again. Items in the trash are not in the results either.',
              )}
            </span>
          </span>
          <Link
            to={paths.hidden}
            className="inline-flex min-h-11 shrink-0 items-center gap-1 text-sm font-semibold md:min-h-8"
          >
            {t('Hidden')}
            <ChevronRightIcon size={16} />
          </Link>
        </li>
        {firstSync.map((account) => (
          <li key={account.id} className="flex items-start gap-3 px-4 py-3">
            <SyncIcon size={18} className="mt-0.5 shrink-0 text-muted-foreground" />
            <span className="flex min-w-0 flex-col gap-0.5">
              <span className="text-sm font-semibold">
                {t('{account} is still in its first sync', { account: account.name })}
              </span>
              <span className="text-cap text-muted-foreground">
                {t('Photos not downloaded yet can be found once the sync is done.')}
              </span>
            </span>
          </li>
        ))}
        <li className="flex items-start gap-3 px-4 py-3">
          <IdCardIcon size={18} className="mt-0.5 shrink-0 text-muted-foreground" />
          <span className="flex min-w-0 flex-col gap-0.5">
            <span className="text-sm font-semibold">
              {t('Only the iCloud accounts you can see are searched')}
            </span>
            {accounts.length ? (
              <span className="text-cap text-muted-foreground">
                {t('Now: {accounts}.', {
                  accounts: joinNames(
                    i18n.language,
                    accounts.map((a) => a.name),
                  ),
                })}
              </span>
            ) : null}
          </span>
        </li>
      </ul>
    </div>
  )
}
