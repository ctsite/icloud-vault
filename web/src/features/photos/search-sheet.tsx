/**
 * The search's filters on phones: a row of glass under the search field
 * with what is applied (each with its ×) and a "Filters" button, which
 * opens a sheet from the bottom: the date, the type, where items are
 * stored, the accounts, the camera, the location, the integration a label
 * came from and favourites; its button shows how many items there are.
 */
import { useId, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { useFacets, useSearchOptions } from '@/api/albums'
import { useBuckets } from '@/api/library'
import type { AccountSummary } from '@/api/types'
import { ChevronLeftIcon, ChevronRightIcon, CloseIcon, SlidersIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { Chip } from '@/components/ui/chip'
import { hintClass, labelClass } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { SegmentedControl } from '@/components/ui/segmented'
import { Select } from '@/components/ui/select'
import { Sheet, SheetContent, SheetTitle } from '@/components/ui/sheet'
import { Switch } from '@/components/ui/switch'
import { formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'

import { presetOf, presetRange, type DatePreset } from './search-dates'
import { mediaName, mediaTypes } from './search-options'
import {
  emptySearch,
  filterCount,
  searchSource,
  type LocationFilter,
  type SearchState,
  type StorageFilter,
} from './search-state'
import { AccountChoices } from './search-toolbar'
import { accountsText, dateText, mediaText, moreCount, useSuggestedValues } from './search-words'

const all = '__all'

/** The row under the phone's search field. */
export function SearchPhoneToolbar({
  state,
  accounts,
  onChange,
  leading,
}: {
  state: SearchState
  accounts: readonly AccountSummary[]
  onChange: (next: SearchState) => void
  /** Before the filters (what is searched, when there are shared albums). */
  leading?: ReactNode
}) {
  const { t, i18n } = useTranslation()
  const [open, setOpen] = useState(false)
  const count = filterCount(state)
  const suggested = useSuggestedValues(state)
  const applied: { key: string; text: string; clear: Partial<SearchState> }[] = []
  const date = dateText(t, state, i18n.language)
  if (date) applied.push({ key: 'date', text: date, clear: { from: '', to: '' } })
  const media = mediaText(t, state, i18n.language)
  if (media) applied.push({ key: 'media', text: media, clear: { media: [] } })
  const owners = accountsText(t, state, accounts)
  if (owners) applied.push({ key: 'accounts', text: owners, clear: { accounts: [] } })
  const more = moreCount(state)
  if (more) {
    applied.push({
      key: 'more',
      text: t('More filters: {n}', { n: formatNumber(more) }),
      clear: { favorite: false, location: 'any', storage: 'all', camera: '', source: '' },
    })
  }
  for (const value of suggested)
    applied.push({ key: value.key, text: value.text, clear: { [value.key]: '' } })

  return (
    <>
      <div
        role="toolbar"
        aria-label={t('Filters')}
        className="glass pointer-events-auto flex min-h-[52px] items-center gap-1 rounded-[26px] p-1"
      >
        <div className="flex min-w-0 flex-1 gap-1 overflow-x-auto [scrollbar-width:none]">
          {leading}
          {applied.length === 0 && !leading ? (
            <button
              type="button"
              onClick={() => setOpen(true)}
              className="inline-flex h-11 shrink-0 items-center rounded-full px-3.5 text-[14px] font-semibold text-glass-foreground"
            >
              {t('Date')}
            </button>
          ) : null}
          {applied.map((filter) => (
            <span
              key={filter.key}
              className="inline-flex h-11 max-w-[240px] shrink-0 items-center gap-0.5 rounded-full bg-glass-selected pl-3.5 text-[14px] font-semibold text-primary shadow-e1"
            >
              <span className="truncate">{filter.text}</span>
              <button
                type="button"
                aria-label={t('Remove filter: {filter}', { filter: filter.text })}
                onClick={() => onChange({ ...state, ...filter.clear })}
                className="inline-grid size-11 shrink-0 place-items-center rounded-full"
              >
                <CloseIcon size={16} />
              </button>
            </span>
          ))}
        </div>
        <button
          type="button"
          onClick={() => setOpen(true)}
          aria-haspopup="dialog"
          className="inline-flex h-11 shrink-0 items-center gap-1.5 rounded-full px-3.5 text-[14px] font-semibold text-glass-foreground"
        >
          <SlidersIcon size={18} />
          {count ? (
            <>
              {/* Read as "Filters (2)"; shown as the name and a badge. */}
              <span className="sr-only">{t('Filters ({n})', { n: formatNumber(count) })}</span>
              <span aria-hidden="true">{t('Filters')}</span>
              <span
                aria-hidden="true"
                className="inline-grid h-5 min-w-5 place-items-center rounded-full bg-glass-selected px-1.5 text-[12px] tabular-nums"
              >
                {formatNumber(count)}
              </span>
            </>
          ) : (
            t('Filters')
          )}
        </button>
      </div>
      <FilterSheet
        open={open}
        onOpenChange={setOpen}
        state={state}
        accounts={accounts}
        onChange={onChange}
      />
    </>
  )
}

function FilterSheet({
  open,
  onOpenChange,
  state,
  accounts,
  onChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  state: SearchState
  accounts: readonly AccountSummary[]
  onChange: (next: SearchState) => void
}) {
  const { t } = useTranslation()
  const [view, setView] = useState<'main' | 'accounts'>('main')
  const total = useBuckets(searchSource(state), 'none').data?.total
  return (
    <Sheet
      open={open}
      onOpenChange={(value) => {
        onOpenChange(value)
        if (!value) setView('main')
      }}
    >
      <SheetContent
        aria-describedby={undefined}
        className="px-4 pb-[max(16px,env(safe-area-inset-bottom))]"
      >
        {view === 'accounts' ? (
          <div className="flex flex-col gap-3 pt-2">
            <div className="flex items-center gap-2">
              <Button
                variant="ghost"
                size="icon"
                aria-label={t('Back to the filters')}
                onClick={() => setView('main')}
              >
                <ChevronLeftIcon />
              </Button>
              <SheetTitle className="text-md">{t('iCloud account')}</SheetTitle>
            </div>
            <AccountChoices state={state} accounts={accounts} onChange={onChange} />
          </div>
        ) : (
          <SheetBody
            state={state}
            accounts={accounts}
            onChange={onChange}
            onAccounts={() => setView('accounts')}
          />
        )}
        <div className="sticky bottom-0 -mx-4 bg-linear-to-t from-popover from-70% to-transparent px-4 pt-4">
          <Button variant="primary" size="lg" block onClick={() => onOpenChange(false)}>
            {total === undefined
              ? t('Show results')
              : t('Show {n} items', {
                  count: total,
                  n: formatNumber(total),
                  defaultValue_one: 'Show {n} item',
                })}
          </Button>
        </div>
      </SheetContent>
    </Sheet>
  )
}

function SheetBody({
  state,
  accounts,
  onChange,
  onAccounts,
}: {
  state: SearchState
  accounts: readonly AccountSummary[]
  onChange: (next: SearchState) => void
  onAccounts: () => void
}) {
  const { t, i18n } = useTranslation()
  const id = useId()
  const facets = useFacets(searchSource(state)).data
  const scope = state.accounts.length ? state.accounts : undefined
  const options = useSearchOptions(scope).data
  const preset = presetOf(state)
  const [custom, setCustom] = useState(!preset && !!(state.from || state.to))
  const section = 'flex flex-col gap-2'
  const date = dateText(t, state, i18n.language)
  const presets: [DatePreset, string][] = [
    ['last30', t('Last 30 days')],
    ['thisYear', t('This year')],
    ['lastYear', t('Last year')],
  ]
  return (
    <div className="flex flex-col gap-5 pt-2">
      <div className="flex items-center justify-between">
        <SheetTitle className="text-lg">{t('Filters')}</SheetTitle>
        <Button
          variant="ghost"
          size="sm"
          disabled={filterCount(state) === 0}
          onClick={() => {
            setCustom(false)
            onChange({ ...emptySearch, q: state.q })
          }}
        >
          {t('Clear all')}
        </Button>
      </div>

      <div className={section}>
        <span id={`${id}-date`} className={labelClass}>
          {t('Date')}
        </span>
        <div role="group" aria-labelledby={`${id}-date`} className="flex flex-wrap gap-2">
          {presets.map(([p, label]) => (
            <Chip
              key={p}
              size="lg"
              className="h-11"
              pressed={preset === p}
              onClick={() =>
                onChange({ ...state, ...(preset === p ? { from: '', to: '' } : presetRange(p)) })
              }
            >
              {label}
            </Chip>
          ))}
          <Chip
            size="lg"
            className="h-11"
            pressed={custom || (!preset && !!date)}
            onClick={() => setCustom(!custom)}
          >
            {!preset && date ? date : t('Custom', { context: 'dates' })}
          </Chip>
        </div>
        {custom ? (
          <div className="grid grid-cols-2 gap-3">
            <label className="flex min-w-0 flex-col gap-1.5">
              <span className={hintClass}>{t('From', { context: 'date' })}</span>
              <Input
                type="date"
                value={state.from}
                max={state.to || undefined}
                onChange={(event) => onChange({ ...state, from: event.target.value })}
                className="num"
              />
            </label>
            <label className="flex min-w-0 flex-col gap-1.5">
              <span className={hintClass}>{t('To', { context: 'date' })}</span>
              <Input
                type="date"
                value={state.to}
                min={state.from || undefined}
                onChange={(event) => onChange({ ...state, to: event.target.value })}
                className="num"
              />
            </label>
          </div>
        ) : null}
      </div>

      <div className={section}>
        <span id={`${id}-type`} className={labelClass}>
          {t('Type')}
        </span>
        <div role="group" aria-labelledby={`${id}-type`} className="flex flex-wrap gap-2">
          {mediaTypes.map((type) => (
            <Chip
              key={type}
              size="lg"
              className="h-11"
              pressed={state.media.includes(type)}
              onClick={() =>
                onChange({
                  ...state,
                  media: state.media.includes(type)
                    ? state.media.filter((m) => m !== type)
                    : [...state.media, type],
                })
              }
            >
              {mediaName(t, type)}
              {facets ? (
                <span className="tabular-nums opacity-70">{formatNumber(facets.media[type])}</span>
              ) : null}
            </Chip>
          ))}
        </div>
      </div>

      <div className={section}>
        <span id={`${id}-storage`} className={labelClass}>
          {t("Where it's stored")}
        </span>
        <SegmentedControl<StorageFilter>
          aria-labelledby={`${id}-storage`}
          value={state.storage}
          onValueChange={(storage) => onChange({ ...state, storage })}
          className="w-full [&>*]:flex-1"
          options={[
            { value: 'all', label: t('All') },
            { value: 'vault', label: t('Only in the vault') },
            { value: 'icloud', label: t('Also in iCloud') },
          ]}
        />
      </div>

      <div className={section}>
        <span id={`${id}-location`} className={labelClass}>
          {t('Location', { context: 'search' })}
        </span>
        <SegmentedControl<LocationFilter>
          aria-labelledby={`${id}-location`}
          value={state.location}
          onValueChange={(location) => onChange({ ...state, location })}
          className="w-full [&>*]:flex-1"
          options={[
            { value: 'any', label: t('Any') },
            { value: 'with', label: t('With a location') },
            { value: 'without', label: t('Without a location') },
          ]}
        />
      </div>

      <div className="flex flex-col overflow-hidden rounded-2xl border border-border bg-card [&>*+*]:border-t [&>*+*]:border-border">
        {accounts.length > 1 ? (
          <button
            type="button"
            onClick={onAccounts}
            className="flex min-h-[52px] items-center gap-3 px-4 text-left text-[15px]"
          >
            <span className="flex-1">{t('iCloud account')}</span>
            <span className="max-w-[50%] truncate text-muted-foreground">
              {accountsText(t, state, accounts) ?? t('All', { context: 'accounts' })}
            </span>
            <ChevronRightIcon size={18} className="shrink-0 text-muted-foreground" />
          </button>
        ) : null}
        <div className="flex min-h-[52px] items-center gap-3 px-4">
          <span id={`${id}-camera`} className="flex-1 text-[15px]">
            {t('Camera')}
          </span>
          <Select
            aria-labelledby={`${id}-camera`}
            value={state.camera || all}
            onValueChange={(camera) => onChange({ ...state, camera: camera === all ? '' : camera })}
            className="h-11 w-auto max-w-[60%] border-0 bg-transparent shadow-none"
            options={[
              { value: all, label: t('All cameras') },
              ...(options?.cameras ?? []).map((c) => ({ value: c.model, label: c.model })),
            ]}
          />
        </div>
        {options?.sources.length ? (
          <div className="flex min-h-[52px] items-center gap-3 px-4">
            <span id={`${id}-source`} className="flex-1 text-[15px]">
              {t('Source from integrations')}
            </span>
            <Select
              aria-labelledby={`${id}-source`}
              value={state.source || all}
              onValueChange={(source) =>
                onChange({ ...state, source: source === all ? '' : source })
              }
              className="h-11 w-auto max-w-[60%] border-0 bg-transparent shadow-none"
              options={[
                { value: all, label: t('All sources') },
                ...options.sources.map((s) => ({ value: s.namespace, label: s.name })),
              ]}
            />
          </div>
        ) : null}
        <div className={cn('flex min-h-[52px] items-center gap-3 px-4')}>
          <label htmlFor={`${id}-favourites`} className="flex-1 text-[15px]">
            {t('Only favourites')}
          </label>
          <Switch
            id={`${id}-favourites`}
            checked={state.favorite}
            onCheckedChange={(checked) => onChange({ ...state, favorite: checked })}
          />
        </div>
      </div>
    </div>
  )
}
