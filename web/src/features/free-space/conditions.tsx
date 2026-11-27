import { useId } from 'react'
import { useTranslation } from 'react-i18next'

import type { AccountSummary, FreeSpaceCriteria, KindCondition, TakenCondition } from '@/api/types'
import { PersonAvatar } from '@/components/ui/avatar'
import { CheckboxLabel } from '@/components/ui/checkbox'
import { Chip } from '@/components/ui/chip'
import { Field, hintClass, labelClass } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { SegmentedControl } from '@/components/ui/segmented'
import { Select } from '@/components/ui/select'
import { Switch } from '@/components/ui/switch'
import { formatBytes, formatNumber } from '@/lib/format'

import { defaultRange } from './flow'

/** The account to free storage for: only the user's own accounts. */
export function AccountSelect({
  accounts,
  value,
  onChange,
  hint = true,
  hideLabel = false,
  className,
}: {
  accounts: readonly AccountSummary[]
  value: string
  onChange: (id: string) => void
  hint?: boolean
  hideLabel?: boolean
  className?: string
}) {
  const { t } = useTranslation()
  return (
    <Field
      label={t('iCloud account')}
      hint={hint ? t('Only accounts you own are listed.') : undefined}
      hideLabel={hideLabel}
      className={className}
    >
      <Select
        value={value}
        onValueChange={onChange}
        className="w-full"
        options={accounts.map((account) => ({
          value: account.id,
          label: (
            <span className="inline-flex items-center gap-2">
              <PersonAvatar size="sm" person={account.owner} />
              {account.name}
            </span>
          ),
        }))}
      />
    </Field>
  )
}

export interface ConditionsProps {
  criteria: FreeSpaceCriteria
  onChange: (criteria: FreeSpaceCriteria) => void
  /** Of the photos matching the other conditions: favourites and shared-library photos. */
  leftOut: { favorites: number; shared: number } | undefined
  largeBytes: number
  /** Whether shared-library photos can be chosen at all (not yet: then they are only explained). */
  sharedLibrary: boolean
  /** A server problem with the dates. */
  rangeError?: string
}

/** Taken when, which kind, how large, and what is left out by default. */
export function Conditions({
  criteria,
  onChange,
  leftOut,
  largeBytes,
  sharedLibrary,
  rangeError,
}: ConditionsProps) {
  const { t } = useTranslation()
  const ids = useId()
  const set = (change: Partial<FreeSpaceCriteria>) => onChange({ ...criteria, ...change })
  const takenOptions: { value: TakenCondition; label: string }[] = [
    { value: 'year', label: t('Over a year ago') },
    { value: 'two_years', label: t('Over two years ago') },
    { value: 'range', label: t('Custom', { context: 'dates' }) },
  ]
  const kindOptions: { value: KindCondition; label: string }[] = [
    { value: 'all', label: t('All') },
    { value: 'videos', label: t('Videos only') },
    { value: 'photos', label: t('Photos only') },
  ]
  const rangeWrong =
    criteria.taken === 'range' && criteria.from && criteria.to && criteria.to < criteria.from
      ? t('The end date is before the start date.')
      : rangeError
  const count = (n: number) => formatNumber(n)
  return (
    <div className="@container flex flex-col gap-5">
      <div className="flex flex-col gap-1.5">
        <span id={`${ids}-taken`} className={labelClass}>
          {t('Taken')}
        </span>
        <SegmentedControl
          aria-labelledby={`${ids}-taken`}
          value={criteria.taken}
          options={takenOptions}
          className="max-w-full flex-wrap self-start max-md:self-stretch [&>*]:grow"
          size="touch"
          onValueChange={(taken) =>
            set(
              taken === 'range'
                ? { taken, ...(criteria.from || criteria.to ? {} : defaultRange(new Date())) }
                : { taken },
            )
          }
        />
        {criteria.taken === 'range' ? (
          <div className="mt-2 grid grid-cols-1 gap-3 @xs:grid-cols-2">
            <Field label={t('From', { context: 'date' })}>
              <Input
                type="date"
                value={criteria.from ?? ''}
                max={criteria.to ?? undefined}
                onChange={(event) => set({ from: event.target.value || null })}
              />
            </Field>
            <Field label={t('To', { context: 'date' })} error={rangeWrong}>
              <Input
                type="date"
                value={criteria.to ?? ''}
                min={criteria.from ?? undefined}
                onChange={(event) => set({ to: event.target.value || null })}
              />
            </Field>
          </div>
        ) : null}
      </div>
      <div className="flex flex-col gap-1.5">
        <span id={`${ids}-kind`} className={labelClass}>
          {t('Kind', { context: 'media' })}
        </span>
        <div role="group" aria-labelledby={`${ids}-kind`} className="flex flex-wrap gap-1.5">
          {kindOptions.map((option) => (
            <Chip
              key={option.value}
              pressed={criteria.kind === option.value}
              onClick={() => set({ kind: option.value })}
              className="max-md:h-11"
            >
              {option.label}
            </Chip>
          ))}
        </div>
      </div>
      <CheckboxLabel
        checked={criteria.largeOnly}
        onChange={(event) => set({ largeOnly: event.target.checked })}
        className="text-sm"
      >
        {t('Only those larger than {size}', { size: formatBytes(largeBytes) })}
      </CheckboxLabel>
      <hr className="m-0 h-px border-0 bg-border" />
      <div className="flex flex-col gap-3.5">
        <p className={labelClass}>{t('Left out by default')}</p>
        <LeaveOut
          id={`${ids}-fav`}
          title={t('Favourites')}
          label={t('Leave out favourites')}
          detail={
            leftOut
              ? criteria.includeFavorites
                ? t('{n} included', { n: count(leftOut.favorites) })
                : t('{n} left out', { n: count(leftOut.favorites) })
              : ' '
          }
          checked={!criteria.includeFavorites}
          onChange={(leave) => set({ includeFavorites: !leave })}
        />
        {sharedLibrary ? (
          <LeaveOut
            id={`${ids}-shared`}
            title={t('Shared library photos')}
            label={t('Leave out shared library photos')}
            detail={
              leftOut
                ? criteria.includeShared
                  ? t('Family members see them too; {n} included', { n: count(leftOut.shared) })
                  : t('Family members see them too; {n} left out', { n: count(leftOut.shared) })
                : ' '
            }
            checked={!criteria.includeShared}
            onChange={(leave) => set({ includeShared: !leave })}
          />
        ) : (
          // Not offered yet: explained, with no switch that would change nothing.
          <div className="flex flex-col gap-0.5">
            <p className="text-sm font-semibold">{t('Shared library photos')}</p>
            <p className="text-cap text-muted-foreground">
              {leftOut
                ? t(
                    "Not offered yet: what moving them does in iCloud hasn't been seen, and family members see them too. {n} stay in iCloud.",
                    { n: count(leftOut.shared) },
                  )
                : ' '}
            </p>
          </div>
        )}
      </div>
    </div>
  )
}

function LeaveOut({
  id,
  title,
  label,
  detail,
  checked,
  onChange,
}: {
  id: string
  title: string
  label: string
  detail: string
  checked: boolean
  onChange: (checked: boolean) => void
}) {
  return (
    <div className="flex items-center justify-between gap-3 max-md:min-h-11">
      <label htmlFor={id} className="flex min-w-0 flex-col">
        <span className="text-sm">{title}</span>
        <span id={`${id}-detail`} className={`${hintClass} tabular-nums`}>
          {detail}
        </span>
      </label>
      <Switch
        id={id}
        aria-label={label}
        aria-describedby={`${id}-detail`}
        checked={checked}
        onCheckedChange={onChange}
      />
    </div>
  )
}
