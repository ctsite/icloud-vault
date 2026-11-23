/**
 * A group's heading: the day (or month when zoomed out), where it was taken,
 * how many items, and "Select" for the whole group; in selection mode a
 * checkbox and how many of the group are chosen. One line, of the grid's
 * header height, whatever it says.
 */
import { useEffect, useRef, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import type { Language } from '@/api/types'
import { CheckCircleIcon, MapPinIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'

import { dayShort, dayTitle, monthTitle, todayKey, yesterdayKey } from './format'

export interface SectionHeaderProps {
  kind: 'day' | 'month'
  /** `YYYY-MM-DD` or `YYYY-MM`. */
  group: string
  count: number
  place: string | null
  /** The page's own heading for the group (the trash's), in place of the date. */
  custom: ReactNode
  selecting: boolean
  /** Without selection, the heading has no select controls. */
  selectable: boolean
  chosen: number
  compact: boolean
  language: Language
  onSelect: (select: boolean) => void
}

export function SectionHeader({
  kind,
  group,
  count,
  place,
  custom,
  selecting,
  selectable,
  chosen,
  compact,
  language,
  onSelect,
}: SectionHeaderProps) {
  const { t } = useTranslation()
  const box = useRef<HTMLInputElement>(null)
  const all = count > 0 && chosen >= count
  const some = chosen > 0 && !all
  useEffect(() => {
    if (box.current) box.current.indeterminate = some
  }, [some])

  const lead =
    kind === 'day' && group === todayKey()
      ? t('Today')
      : kind === 'day' && group === yesterdayKey()
        ? t('Yesterday')
        : null
  const title = kind === 'month' ? monthTitle(group, language) : dayTitle(group, language)
  const name = kind === 'month' ? title : dayShort(group, language)
  const countText = selecting
    ? t('{chosen} of {count} selected', {
        chosen: formatNumber(chosen, language),
        count: formatNumber(count, language),
      })
    : t('{n} items', {
        count,
        n: formatNumber(count, language),
        defaultValue_one: '{n} item',
      })

  const checkbox =
    selecting && selectable ? (
      <input
        ref={box}
        type="checkbox"
        checked={all}
        onChange={() => onSelect(!all)}
        aria-label={t('Select all items of {date}', { date: name })}
        className={cn('m-0 size-[18px] shrink-0 accent-primary', compact && 'size-5')}
      />
    ) : null

  if (compact) {
    const sub =
      kind === 'day'
        ? lead
          ? place
            ? t('{day} · {place}', { day: dayShort(group, language), place })
            : dayShort(group, language)
          : place
        : null
    const heading = (
      <span className="flex min-w-0 items-baseline gap-2">
        <span className={cn('text-md', custom ? 'min-w-0' : 'shrink-0')}>
          {custom ?? lead ?? (kind === 'month' ? title : name)}
        </span>
        {custom || !sub ? null : (
          <span className="truncate text-cap text-muted-foreground">{sub}</span>
        )}
      </span>
    )
    return (
      <div className="flex h-11 items-end gap-2 px-4 pb-2">
        <h2 className="min-w-0 flex-1">
          {checkbox ? (
            <label className="flex min-w-0 items-center gap-2.5">
              {checkbox}
              {heading}
            </label>
          ) : (
            heading
          )}
        </h2>
        {selecting ? (
          <span className="shrink-0 text-cap text-faint-foreground tabular-nums">{countText}</span>
        ) : null}
      </div>
    )
  }

  const heading = custom ?? (
    <span className="flex min-w-0 items-baseline gap-2.5">
      {lead && !selecting ? <span className="shrink-0 text-md">{lead}</span> : null}
      <span
        className={cn(
          'shrink-0',
          lead && !selecting ? 'text-sm font-medium text-muted-foreground' : 'text-md',
        )}
      >
        {title}
      </span>
    </span>
  )
  return (
    <div className="flex h-8 items-center gap-3.5">
      <h2 className={cn('flex min-w-0 items-baseline', custom ? 'shrink' : 'shrink-0')}>
        {checkbox ? (
          <label className="flex min-w-0 cursor-pointer items-center gap-2.5">
            {checkbox}
            {heading}
          </label>
        ) : (
          heading
        )}
      </h2>
      {place && !custom ? (
        <span
          className={cn(
            'inline-flex min-w-0 items-center gap-1 text-sm text-muted-foreground',
            selecting && 'gap-0',
          )}
        >
          {selecting ? null : <MapPinIcon size={16} className="shrink-0" />}
          <span className="truncate">{place}</span>
        </span>
      ) : null}
      <span className="ml-auto shrink-0 text-cap text-faint-foreground tabular-nums">
        {countText}
      </span>
      {selectable && !selecting ? (
        <Button
          variant="ghost"
          size="sm"
          className="shrink-0"
          aria-label={t('Select all items of {date}', { date: name })}
          onClick={() => onSelect(true)}
        >
          <CheckCircleIcon size={16} />
          {t('Select')}
        </Button>
      ) : null}
    </div>
  )
}

/** The page's own group heading, as the grid's `header` prop gives it. */
export type CustomHeader = (
  day: string,
  items: readonly import('@/api/types').AssetSummary[],
) => ReactNode
