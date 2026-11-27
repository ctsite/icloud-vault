/**
 * The search's filters as a toolbar under the top bar (desktops): the date,
 * the media type, the iCloud account and "More filters", each a button that
 * opens a small window of thick glass outside the bar. An applied filter's
 * button shows its value and has its own ×. A place or an album chosen from
 * the suggestions shows as a value of its own.
 */
import type { TFunction } from 'i18next'
import { useId, useMemo, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { useFacets, useSearchOptions } from '@/api/albums'
import { useBuckets } from '@/api/library'
import type { AccountSummary } from '@/api/types'
import { CalendarIcon, ChevronDownIcon, CloseIcon, SlidersIcon } from '@/components/icons/icons'
import { PersonAvatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { hintClass, labelClass } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import {
  Popover,
  PopoverAnchor,
  PopoverClose,
  PopoverContent,
  PopoverTrigger,
} from '@/components/ui/popover'
import { SegmentedControl } from '@/components/ui/segmented'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'

import {
  monthRange,
  monthsBetween,
  presetOf,
  presetRange,
  today,
  type DatePreset,
} from './search-dates'
import { mediaName, mediaTypes } from './search-options'
import {
  accountsText,
  dateText,
  mediaText,
  moreCount,
  useDebounced,
  useSuggestedValues,
} from './search-words'
import {
  emptySearch,
  filterCount,
  searchSource,
  type LocationFilter,
  type SearchState,
  type StorageFilter,
} from './search-state'

const all = '__all'

const pillClass =
  'inline-flex h-10 shrink-0 items-center gap-1.5 rounded-full px-3.5 text-[14px] font-semibold whitespace-nowrap text-glass-foreground hover:bg-glass-hover [&>svg]:shrink-0'
const appliedClass =
  'bg-glass-selected text-primary shadow-e1 hover:bg-glass-selected [&_svg]:text-current'

/**
 * A filter's button: its name and a chevron, or, once applied, its value
 * and a separate × that clears it (two buttons side by side in one pill).
 */
function FilterButton({
  label,
  value,
  valueLabel,
  icon,
  onClear,
  clearLabel,
  open,
  onOpenChange,
  children,
  panelClassName,
}: {
  label: string
  value: string | null
  /** The applied button's name when the value alone says what it is. */
  valueLabel?: string
  icon?: ReactNode
  onClear: () => void
  clearLabel: string
  open: boolean
  onOpenChange: (open: boolean) => void
  children: ReactNode
  panelClassName?: string
}) {
  const { t } = useTranslation()
  return (
    <Popover open={open} onOpenChange={onOpenChange}>
      {/* The pill stays the same element applied or not, so an open window keeps its place. */}
      <PopoverAnchor asChild>
        <span
          className={cn(
            'inline-flex h-10 max-w-[320px] shrink-0 items-center rounded-full',
            value && appliedClass,
          )}
        >
          <PopoverTrigger asChild>
            <button
              type="button"
              aria-label={
                value ? (valueLabel ?? t('{filter}: {value}', { filter: label, value })) : undefined
              }
              className={cn(
                'inline-flex h-10 min-w-0 items-center gap-1.5 rounded-full pl-3.5 text-[14px] font-semibold whitespace-nowrap [&>svg]:shrink-0',
                value ? 'pr-1.5' : 'pr-3.5 text-glass-foreground hover:bg-glass-hover',
              )}
            >
              {icon}
              {value ? (
                <span className="truncate">{value}</span>
              ) : (
                <>
                  {label}
                  <ChevronDownIcon size={16} className="text-glass-muted-foreground" />
                </>
              )}
            </button>
          </PopoverTrigger>
          {value ? (
            <button
              type="button"
              aria-label={clearLabel}
              onClick={onClear}
              className="mr-1 inline-grid size-8 shrink-0 place-items-center rounded-full hover:bg-glass-hover"
            >
              <CloseIcon size={16} />
            </button>
          ) : null}
        </span>
      </PopoverAnchor>
      <PopoverContent aria-label={label} className={panelClassName}>
        {children}
      </PopoverContent>
    </Popover>
  )
}

/** A value from the suggestions (a place, an album) as a pill with its ×. */
function ValuePill({
  text,
  onClear,
  clearLabel,
}: {
  text: string
  onClear: () => void
  clearLabel: string
}) {
  return (
    <span
      className={cn(
        'inline-flex h-10 max-w-[300px] shrink-0 items-center gap-1 rounded-full pl-3.5 text-[14px] font-semibold',
        appliedClass,
      )}
    >
      <span className="truncate">{text}</span>
      <button
        type="button"
        aria-label={clearLabel}
        onClick={onClear}
        className="mr-1 inline-grid size-8 shrink-0 place-items-center rounded-full hover:bg-glass-hover"
      >
        <CloseIcon size={16} />
      </button>
    </span>
  )
}

export function SearchToolbar({
  state,
  accounts,
  onChange,
  leading,
}: {
  state: SearchState
  /** The accounts the user sees. */
  accounts: readonly AccountSummary[]
  onChange: (next: SearchState) => void
  /** Before the filters: what is searched (all, photos, files), for those who see files. */
  leading?: ReactNode
}) {
  const { t, i18n } = useTranslation()
  const language = i18n.language
  const [open, setOpen] = useState<'date' | 'type' | 'accounts' | 'more' | null>(null)
  const toggle = (name: typeof open) => (value: boolean) => setOpen(value ? name : null)
  const more = moreCount(state)
  const suggested = useSuggestedValues(state)
  const remove = (filter: string) => t('Remove filter: {filter}', { filter })

  return (
    <div
      role="toolbar"
      aria-label={t('Filters')}
      className="glass pointer-events-auto flex min-h-[52px] flex-wrap items-center gap-1 rounded-[26px] p-1.5"
    >
      {leading ? (
        <>
          {leading}
          <span aria-hidden="true" className="mx-1 h-6 w-px shrink-0 bg-glass-stroke" />
        </>
      ) : null}
      <FilterButton
        label={t('Date')}
        value={dateText(t, state, language)}
        icon={<CalendarIcon size={18} />}
        onClear={() => onChange({ ...state, from: '', to: '' })}
        clearLabel={remove(t('Date'))}
        open={open === 'date'}
        onOpenChange={toggle('date')}
        panelClassName="w-[400px]"
      >
        <DatePanel
          state={state}
          onApply={(range) => {
            onChange({ ...state, ...range })
            setOpen(null)
          }}
        />
      </FilterButton>
      <FilterButton
        label={t('Type')}
        value={mediaText(t, state, language)}
        onClear={() => onChange({ ...state, media: [] })}
        clearLabel={remove(t('Type'))}
        open={open === 'type'}
        onOpenChange={toggle('type')}
        panelClassName="w-[280px]"
      >
        <TypeChoices state={state} onChange={onChange} />
      </FilterButton>
      {accounts.length > 1 ? (
        <FilterButton
          label={t('iCloud account')}
          value={accountsText(t, state, accounts)}
          onClear={() => onChange({ ...state, accounts: [] })}
          clearLabel={remove(t('iCloud account'))}
          open={open === 'accounts'}
          onOpenChange={toggle('accounts')}
          panelClassName="w-[300px]"
        >
          <AccountChoices state={state} accounts={accounts} onChange={onChange} />
        </FilterButton>
      ) : null}
      <FilterButton
        label={t('More filters')}
        value={more ? t('More filters: {n}', { n: formatNumber(more) }) : null}
        valueLabel={more ? t('More filters: {n}', { n: formatNumber(more) }) : undefined}
        icon={<SlidersIcon size={18} />}
        onClear={() =>
          onChange({
            ...state,
            favorite: false,
            location: 'any',
            storage: 'all',
            camera: '',
            source: '',
          })
        }
        clearLabel={remove(t('More filters'))}
        open={open === 'more'}
        onOpenChange={toggle('more')}
        panelClassName="w-[400px]"
      >
        <MoreChoices state={state} onChange={onChange} />
      </FilterButton>
      {suggested.map((value) => (
        <ValuePill
          key={value.key}
          text={value.text}
          clearLabel={remove(value.text)}
          onClear={() => onChange({ ...state, [value.key]: '' })}
        />
      ))}
      <span className="min-w-2 flex-1" />
      {filterCount(state) > 0 ? (
        <button
          type="button"
          className={pillClass}
          onClick={() => onChange({ ...emptySearch, q: state.q })}
        >
          {t('Clear all')}
        </button>
      ) : null}
    </div>
  )
}

/** The media types, with how many of each the search finds. */
export function TypeChoices({
  state,
  onChange,
}: {
  state: SearchState
  onChange: (next: SearchState) => void
}) {
  const { t } = useTranslation()
  const facets = useFacets(searchSource(state)).data
  return (
    <fieldset className="m-0 flex min-w-0 flex-col gap-0.5 border-0 p-0">
      <legend className={cn(labelClass, 'mb-1.5 p-0')}>{t('Type')}</legend>
      {mediaTypes.map((type) => (
        <label key={type} className="flex min-h-11 items-center gap-2.5 text-[14.5px] md:min-h-9">
          <Checkbox
            checked={state.media.includes(type)}
            onChange={(event) =>
              onChange({
                ...state,
                media: event.target.checked
                  ? [...state.media, type]
                  : state.media.filter((m) => m !== type),
              })
            }
          />
          <span className="flex-1">{mediaName(t, type)}</span>
          {facets ? (
            <span className="text-cap text-muted-foreground tabular-nums">
              {formatNumber(facets.media[type])}
            </span>
          ) : null}
        </label>
      ))}
    </fieldset>
  )
}

/** The iCloud accounts to search in. */
export function AccountChoices({
  state,
  accounts,
  onChange,
}: {
  state: SearchState
  accounts: readonly AccountSummary[]
  onChange: (next: SearchState) => void
}) {
  const { t } = useTranslation()
  return (
    <fieldset className="m-0 flex min-w-0 flex-col gap-0.5 border-0 p-0">
      <legend className={cn(labelClass, 'mb-1.5 p-0')}>{t('iCloud account')}</legend>
      {accounts.map((account) => (
        <label
          key={account.id}
          className="flex min-h-11 items-center gap-2.5 text-[14.5px] md:min-h-9"
        >
          <Checkbox
            checked={state.accounts.includes(account.id)}
            onChange={(event) =>
              onChange({
                ...state,
                accounts: event.target.checked
                  ? [...state.accounts, account.id]
                  : state.accounts.filter((a) => a !== account.id),
              })
            }
          />
          <PersonAvatar size="sm" person={account.owner} />
          <span className="min-w-0 truncate">{account.name}</span>
        </label>
      ))}
    </fieldset>
  )
}

/** Favourites, location, where items are stored, camera and the integration a label came from. */
export function MoreChoices({
  state,
  onChange,
  footer = true,
}: {
  state: SearchState
  onChange: (next: SearchState) => void
  /** The count and the buttons at the bottom (the popover; the phone's sheet has its own). */
  footer?: boolean
}) {
  const { t } = useTranslation()
  const id = useId()
  const scope = state.accounts.length ? state.accounts : undefined
  const options = useSearchOptions(scope).data
  const total = useBuckets(searchSource(state), 'none').data?.total
  return (
    <div className="flex flex-col gap-4">
      <div className="flex items-center justify-between gap-3">
        <span className="flex flex-col">
          <label htmlFor={`${id}-favourites`} className={labelClass}>
            {t('Only favourites')}
          </label>
          <span className={hintClass}>{t('The same as the hearts in iCloud')}</span>
        </span>
        <Switch
          id={`${id}-favourites`}
          checked={state.favorite}
          onCheckedChange={(checked) => onChange({ ...state, favorite: checked })}
        />
      </div>
      <div className="flex flex-col gap-2">
        <span id={`${id}-location`} className={labelClass}>
          {t('Location', { context: 'search' })}
        </span>
        <SegmentedControl<LocationFilter>
          aria-labelledby={`${id}-location`}
          value={state.location}
          onValueChange={(location) => onChange({ ...state, location })}
          className="self-start"
          options={[
            { value: 'any', label: t('Any') },
            { value: 'with', label: t('With a location') },
            { value: 'without', label: t('Without a location') },
          ]}
        />
      </div>
      <div className="flex flex-col gap-2">
        <span id={`${id}-storage`} className={labelClass}>
          {t("Where it's stored")}
        </span>
        <SegmentedControl<StorageFilter>
          aria-labelledby={`${id}-storage`}
          value={state.storage}
          onValueChange={(storage) => onChange({ ...state, storage })}
          className="flex-wrap self-start"
          options={[
            { value: 'all', label: t('All') },
            { value: 'vault', label: t('Only in the vault') },
            { value: 'icloud', label: t('Also in iCloud') },
          ]}
        />
      </div>
      <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
        <div className="flex min-w-0 flex-col gap-1.5">
          <span id={`${id}-camera`} className={labelClass}>
            {t('Camera')}
          </span>
          <Select
            aria-labelledby={`${id}-camera`}
            value={state.camera || all}
            onValueChange={(camera) => onChange({ ...state, camera: camera === all ? '' : camera })}
            options={[
              { value: all, label: t('All cameras') },
              ...(options?.cameras ?? []).map((c) => ({ value: c.model, label: c.model })),
            ]}
          />
        </div>
        {options?.sources.length || state.source ? (
          <div className="flex min-w-0 flex-col gap-1.5">
            <span id={`${id}-source`} className={labelClass}>
              {t('Source from integrations')}
            </span>
            <Select
              aria-labelledby={`${id}-source`}
              value={state.source || all}
              onValueChange={(source) =>
                onChange({ ...state, source: source === all ? '' : source })
              }
              options={[
                { value: all, label: t('All sources') },
                ...(options?.sources ?? []).map((s) => ({ value: s.namespace, label: s.name })),
              ]}
            />
          </div>
        ) : null}
      </div>
      {footer ? (
        <div className="flex items-center gap-2 border-t border-border pt-3">
          <span className="flex-1 text-cap text-muted-foreground" aria-live="polite">
            {total === undefined
              ? ' '
              : t('{n} items match', {
                  count: total,
                  n: formatNumber(total),
                  defaultValue_one: '{n} item matches',
                })}
          </span>
          <Button
            variant="ghost"
            size="sm"
            disabled={moreCount(state) === 0}
            onClick={() =>
              onChange({
                ...state,
                favorite: false,
                location: 'any',
                storage: 'all',
                camera: '',
                source: '',
              })
            }
          >
            {t('Clear')}
          </Button>
          <PopoverClose asChild>
            <Button variant="primary" size="sm">
              {t('Done')}
            </Button>
          </PopoverClose>
        </div>
      ) : null}
    </div>
  )
}

function presetName(t: TFunction, preset: DatePreset | 'custom'): string {
  switch (preset) {
    case 'last30':
      return t('Last 30 days')
    case 'thisYear':
      return t('This year')
    case 'lastYear':
      return t('Last year')
    case 'custom':
      return t('Custom', { context: 'dates' })
  }
}

/** The months the library has photos in, oldest first, through this month. */
function useLibraryMonths(state: SearchState): { months: string[]; counts: Map<string, number> } {
  const source = searchSource({ ...emptySearch, accounts: state.accounts })
  const buckets = useBuckets(source, 'month').data?.buckets
  return useMemo(() => {
    const counts = new Map((buckets ?? []).map((b) => [b.key, b.count]))
    const keys = [...counts.keys()].sort()
    const now = today().slice(0, 7)
    const first = keys[0]
    if (!first) return { months: [], counts }
    const last = (keys[keys.length - 1] ?? now) > now ? (keys[keys.length - 1] ?? now) : now
    // From January of the first year, so the ruler starts on a year.
    return { months: monthsBetween(`${first.slice(0, 4)}-01`, last), counts }
  }, [buckets])
}

/**
 * The date window: common ranges, a ruler of the library's months with two
 * handles, the two days (to the day if wanted), how many items the range
 * holds, Clear and Apply.
 */
export function DatePanel({
  state,
  onApply,
  applyLabel,
}: {
  state: SearchState
  onApply: (range: { from: string; to: string }) => void
  applyLabel?: string
}) {
  const { t, i18n } = useTranslation()
  const id = useId()
  const [draft, setDraft] = useState({ from: state.from, to: state.to })
  const [custom, setCustom] = useState(false)
  const { months, counts } = useLibraryMonths(state)
  const shown = useDebounced(draft, 250)
  const total = useBuckets(searchSource({ ...state, ...shown }), 'none').data?.total
  const preset = custom ? null : presetOf(draft)
  const current: DatePreset | 'custom' | null =
    preset ?? (custom || draft.from || draft.to ? 'custom' : null)

  return (
    <div className="flex flex-col gap-4">
      <div role="group" aria-label={t('Date range')} className="flex flex-wrap gap-1.5">
        {(['last30', 'thisYear', 'lastYear', 'custom'] as const).map((p) => (
          <button
            key={p}
            type="button"
            aria-pressed={current === p}
            onClick={() => {
              if (p === 'custom') {
                setCustom(true)
                return
              }
              setCustom(false)
              setDraft(presetRange(p))
            }}
            className={cn(
              'inline-flex h-9 items-center rounded-full border border-border px-3.5 text-[13.5px] font-semibold hover:bg-muted',
              'aria-pressed:border-foreground aria-pressed:bg-foreground aria-pressed:text-background',
            )}
          >
            {presetName(t, p)}
          </button>
        ))}
      </div>
      {months.length > 1 ? (
        <MonthRuler
          months={months}
          counts={counts}
          range={draft}
          language={i18n.language}
          onChange={(range) => {
            setCustom(true)
            setDraft(range)
          }}
        />
      ) : null}
      <div className="grid grid-cols-2 gap-3">
        <label className="flex min-w-0 flex-col gap-1.5">
          <span className={labelClass}>{t('From', { context: 'date' })}</span>
          <Input
            type="date"
            value={draft.from}
            max={draft.to || undefined}
            onChange={(event) => {
              setCustom(true)
              setDraft({ ...draft, from: event.target.value })
            }}
            className="num"
          />
        </label>
        <label className="flex min-w-0 flex-col gap-1.5">
          <span className={labelClass}>{t('To', { context: 'date' })}</span>
          <Input
            type="date"
            value={draft.to}
            min={draft.from || undefined}
            onChange={(event) => {
              setCustom(true)
              setDraft({ ...draft, to: event.target.value })
            }}
            className="num"
          />
        </label>
      </div>
      {months.length > 1 ? (
        <p id={`${id}-hint`} className={hintClass}>
          {t(
            'The ruler shows the years your library has photos in, one mark a month. The days can be typed too.',
          )}
        </p>
      ) : null}
      <div className="flex items-center gap-2 border-t border-border pt-3">
        <span className="flex-1 text-cap text-muted-foreground" aria-live="polite">
          {total === undefined || (!draft.from && !draft.to)
            ? ' '
            : t('{n} items in this time', {
                count: total,
                n: formatNumber(total),
                defaultValue_one: '{n} item in this time',
              })}
        </span>
        <Button
          variant="ghost"
          size="sm"
          disabled={!draft.from && !draft.to}
          onClick={() => {
            setCustom(false)
            setDraft({ from: '', to: '' })
          }}
        >
          {t('Clear')}
        </Button>
        <Button variant="primary" size="sm" onClick={() => onApply(draft)}>
          {applyLabel ?? t('Apply')}
        </Button>
      </div>
    </div>
  )
}

function monthName(month: string, language: string): string {
  return new Intl.DateTimeFormat(language, {
    year: 'numeric',
    month: 'long',
    timeZone: 'UTC',
  }).format(new Date(`${month}-15T12:00:00Z`))
}

/**
 * A ruler of months with two handles (two range inputs over the same
 * track): the months between them are the range, in whole months.
 */
function MonthRuler({
  months,
  counts,
  range,
  language,
  onChange,
}: {
  months: readonly string[]
  counts: ReadonlyMap<string, number>
  range: { from: string; to: string }
  language: string
  onChange: (range: { from: string; to: string }) => void
}) {
  const { t } = useTranslation()
  const last = months.length - 1
  const indexOf = (day: string, fallback: number) => {
    if (!day) return fallback
    const month = day.slice(0, 7)
    if (month < (months[0] ?? '')) return 0
    if (month > (months[last] ?? '')) return last
    const i = months.indexOf(month)
    return i < 0 ? fallback : i
  }
  const start = indexOf(range.from, 0)
  const end = Math.max(start, indexOf(range.to, last))
  const pct = (i: number) => (last ? (i / last) * 100 : 0)
  const set = (a: number, b: number) =>
    onChange(monthRange(months[Math.min(a, b)] ?? '', months[Math.max(a, b)] ?? ''))
  const januaries = months.map((m, i) => ({ m, i })).filter(({ m }) => m.endsWith('-01'))
  // Every year while they fit, every other one when there are many.
  const years = januaries.filter((_, k) => januaries.length <= 8 || k % 2 === 0)
  const chosen = !!(range.from || range.to)
  return (
    <div className="flex flex-col gap-1">
      <div className="month-ruler relative h-9">
        {chosen ? (
          <div
            aria-hidden="true"
            className="absolute inset-y-0 rounded-md bg-primary-soft"
            style={{ left: `${pct(start)}%`, width: `${pct(end) - pct(start)}%` }}
          />
        ) : null}
        <div
          aria-hidden="true"
          className="absolute inset-x-0 bottom-1.5 flex h-6 items-end justify-between"
        >
          {months.map((m) => (
            <span
              key={m}
              className={cn(
                'w-px shrink-0 bg-muted-foreground/50',
                m.endsWith('-01') ? 'h-5 bg-muted-foreground' : counts.get(m) ? 'h-3.5' : 'h-2',
              )}
            />
          ))}
        </div>
        <input
          type="range"
          min={0}
          max={last}
          value={start}
          aria-label={t('Start of the range')}
          aria-valuetext={monthName(months[start] ?? '', language)}
          onChange={(event) => set(Number(event.target.value), end)}
        />
        <input
          type="range"
          min={0}
          max={last}
          value={end}
          aria-label={t('End of the range')}
          aria-valuetext={monthName(months[end] ?? '', language)}
          onChange={(event) => set(start, Number(event.target.value))}
        />
      </div>
      <div
        aria-hidden="true"
        className="relative h-4 text-micro text-muted-foreground tabular-nums"
      >
        {years.map(({ m, i }) => (
          <span
            key={m}
            className={cn(
              'absolute',
              i === 0 ? '' : i === last ? '-translate-x-full' : '-translate-x-1/2',
            )}
            style={{ left: `${pct(i)}%` }}
          >
            {m.slice(0, 4)}
          </span>
        ))}
      </div>
    </div>
  )
}
