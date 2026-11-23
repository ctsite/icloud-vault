/**
 * Search filters: dates, media types (with how many of each the search
 * finds), accounts, favourites, location and place, where items are
 * stored, camera, album and the integration a label came from. Each change
 * applies at once (the search lives in the address).
 */
import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { useAlbums, useFacets, useSearchOptions } from '@/api/albums'
import type { AccountSummary } from '@/api/types'
import { Avatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Field, hintClass, labelClass } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { SegmentedControl } from '@/components/ui/segmented'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'

import { mediaName, mediaTypes } from './search-options'
import {
  emptySearch,
  filterCount,
  searchSource,
  type LocationFilter,
  type SearchState,
  type StorageFilter,
} from './search-state'

const all = '__all'

const fieldset = 'm-0 flex min-w-0 flex-col border-0 p-0'
const legend = cn(labelClass, 'mb-2 p-0')
const checkRow = 'flex min-h-11 items-center gap-2.5 text-[14.5px] md:min-h-8'

export function SearchFilters({
  state,
  accounts,
  onChange,
  className,
}: {
  state: SearchState
  /** The accounts the user sees (the account filter lists only these). */
  accounts: readonly AccountSummary[]
  onChange: (next: SearchState) => void
  className?: string
}) {
  const { t } = useTranslation()
  const id = useId()
  const scope = state.accounts.length ? state.accounts : undefined
  const facets = useFacets(searchSource(state)).data
  const options = useSearchOptions(scope).data
  const albums = useAlbums(scope).data?.albums.filter((a) => a.kind === 'album') ?? []
  const [place, setPlace] = useState(state.place)
  const [shownPlace, setShownPlace] = useState(state.place)
  if (shownPlace !== state.place) {
    setShownPlace(state.place)
    setPlace(state.place)
  }
  const commitPlace = () => {
    if (place.trim() !== state.place) onChange({ ...state, place: place.trim() })
  }
  const toggle = <T,>(list: readonly T[], value: T, on: boolean): T[] =>
    on ? [...list, value] : list.filter((v) => v !== value)

  return (
    <form
      aria-label={t('Filters')}
      noValidate
      onSubmit={(event) => {
        event.preventDefault()
        commitPlace()
      }}
      className={cn('flex flex-col gap-[22px]', className)}
    >
      <div className="flex items-center justify-between">
        <h2 className="text-md">{t('Filters')}</h2>
        <Button
          variant="ghost"
          size="sm"
          disabled={filterCount(state) === 0}
          onClick={() => onChange({ ...emptySearch, q: state.q })}
        >
          {t('Clear all')}
        </Button>
      </div>

      <fieldset className={fieldset}>
        <legend className={legend}>{t('Date range')}</legend>
        <div className="grid grid-cols-2 gap-2 lg:grid-cols-1">
          <label className="flex min-w-0 flex-col gap-1">
            <span className={hintClass}>{t('From', { context: 'date' })}</span>
            <Input
              type="date"
              value={state.from}
              max={state.to || undefined}
              onChange={(event) => onChange({ ...state, from: event.target.value })}
              className="num"
            />
          </label>
          <label className="flex min-w-0 flex-col gap-1">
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
      </fieldset>

      <fieldset className={cn(fieldset, 'gap-0.5')}>
        <legend className={legend}>{t('Media type')}</legend>
        {mediaTypes.map((type) => (
          <label key={type} className={checkRow}>
            <Checkbox
              checked={state.media.includes(type)}
              onChange={(event) =>
                onChange({ ...state, media: toggle(state.media, type, event.target.checked) })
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

      {accounts.length > 1 ? (
        <fieldset className={cn(fieldset, 'gap-0.5')}>
          <legend className={legend}>{t('iCloud account')}</legend>
          {accounts.map((account) => (
            <label key={account.id} className={checkRow}>
              <Checkbox
                checked={state.accounts.includes(account.id)}
                onChange={(event) =>
                  onChange({
                    ...state,
                    accounts: toggle(state.accounts, account.id, event.target.checked),
                  })
                }
              />
              <Avatar
                size="sm"
                name={account.owner.displayName}
                colorIndex={account.owner.avatarColor}
              />
              <span className="min-w-0 truncate">{account.name}</span>
            </label>
          ))}
        </fieldset>
      ) : null}

      <div className="flex min-h-11 items-center justify-between gap-3">
        <label htmlFor={`${id}-favourites`} className={labelClass}>
          {t('Only favourites')}
        </label>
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
        {state.location !== 'without' ? (
          <Field label={t('Place', { context: 'search' })} hideLabel>
            <Input
              type="search"
              value={place}
              placeholder={t('Part of a place name')}
              onChange={(event) => setPlace(event.target.value)}
              onBlur={commitPlace}
              enterKeyHint="search"
            />
          </Field>
        ) : null}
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

      <Field label={t('Camera')}>
        <Select
          value={state.camera || all}
          onValueChange={(camera) => onChange({ ...state, camera: camera === all ? '' : camera })}
          options={[
            { value: all, label: t('All cameras') },
            ...(options?.cameras ?? []).map((c) => ({ value: c.model, label: c.model })),
          ]}
        />
      </Field>

      <Field label={t('Album')}>
        <Select
          value={state.album || all}
          onValueChange={(album) => onChange({ ...state, album: album === all ? '' : album })}
          options={[
            { value: all, label: t('All albums') },
            ...albums.map((a) => ({ value: a.id, label: a.name ?? t('Untitled album') })),
          ]}
        />
      </Field>

      {options?.sources.length ? (
        <Field label={t('Source from integrations')}>
          <Select
            value={state.source || all}
            onValueChange={(source) => onChange({ ...state, source: source === all ? '' : source })}
            options={[
              { value: all, label: t('All sources') },
              ...options.sources.map((s) => ({ value: s.namespace, label: s.name })),
            ]}
          />
        </Field>
      ) : null}
    </form>
  )
}
