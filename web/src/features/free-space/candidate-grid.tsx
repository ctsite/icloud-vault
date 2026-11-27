import { useRef, useState, type KeyboardEvent } from 'react'
import { useTranslation } from 'react-i18next'

import type { FreeSpaceCandidate } from '@/api/types'
import { CheckIcon } from '@/components/icons/icons'
import { formatBytes, formatDate } from '@/lib/format'
import { cn } from '@/lib/utils'

import type { Excluded } from './flow'

/** How many columns a CSS grid shows now. */
function columnsOf(grid: HTMLElement): number {
  const template = getComputedStyle(grid).gridTemplateColumns
  return Math.max(1, template.split(' ').filter(Boolean).length)
}

/**
 * The candidates as photo tiles, all chosen at first; a press leaves one out
 * (and brings it back). One tab stop: the arrow keys, Home and End move
 * between the tiles, Space or Enter toggles one.
 */
export function CandidateGrid({
  items,
  excluded,
  onToggle,
  label,
  className,
}: {
  items: readonly FreeSpaceCandidate[]
  excluded: Excluded
  onToggle: (item: FreeSpaceCandidate) => void
  label: string
  className?: string
}) {
  const { t } = useTranslation()
  const grid = useRef<HTMLDivElement>(null)
  const [active, setActive] = useState(0)
  const current = Math.min(active, Math.max(0, items.length - 1))

  const move = (event: KeyboardEvent<HTMLButtonElement>) => {
    const element = grid.current
    if (!element || items.length === 0) return
    const columns = columnsOf(element)
    const steps: Record<string, number> = {
      ArrowRight: 1,
      ArrowLeft: -1,
      ArrowDown: columns,
      ArrowUp: -columns,
    }
    let next: number | null = null
    if (event.key in steps) next = current + (steps[event.key] ?? 0)
    if (event.key === 'Home') next = 0
    if (event.key === 'End') next = items.length - 1
    if (next === null) return
    event.preventDefault()
    const target = Math.max(0, Math.min(items.length - 1, next))
    setActive(target)
    element.querySelectorAll<HTMLButtonElement>('button')[target]?.focus()
  }

  return (
    <div
      ref={grid}
      role="group"
      aria-label={label}
      className={cn(
        'grid grid-cols-[repeat(auto-fill,minmax(min(96px,100%),1fr))] gap-1 max-md:grid-cols-4 max-md:gap-0.5',
        className,
      )}
    >
      {items.map((item, index) => {
        const selected = !(item.id in excluded)
        const date = item.takenAt ? formatDate(item.takenAt) : t('No date')
        const size = formatBytes(item.bytes)
        return (
          <button
            key={item.id}
            type="button"
            tabIndex={index === current ? 0 : -1}
            aria-pressed={selected}
            aria-label={
              item.kind === 'video'
                ? t('Video, {date}, {size}', { date, size })
                : t('Photo, {date}, {size}', { date, size })
            }
            onFocus={() => setActive(index)}
            onKeyDown={move}
            onClick={() => onToggle(item)}
            className="group relative aspect-square overflow-hidden rounded-photo border-0 bg-photo-placeholder p-0"
          >
            {/* No thumbnail yet (the server makes them after the sync): the tile's colour stands in. */}
            {item.thumbnail ? (
              <img
                src={item.thumbnail}
                alt=""
                loading="lazy"
                decoding="async"
                draggable={false}
                className="absolute inset-0 size-full object-cover"
              />
            ) : null}
            <span
              aria-hidden="true"
              className={cn(
                'absolute inset-0',
                selected && 'bg-white/15 shadow-[inset_0_0_0_3px_var(--primary)] dark:bg-black/20',
              )}
            />
            <span
              aria-hidden="true"
              className={cn(
                'absolute top-2 left-2 grid size-6 place-items-center rounded-full border-2 shadow-[0_1px_3px_rgba(0,0,0,0.35)]',
                selected
                  ? 'border-primary bg-primary text-primary-foreground'
                  : 'border-white bg-photo-badge/40 text-transparent',
              )}
            >
              <CheckIcon size={14} strokeWidth={2.6} />
            </span>
            {item.kind === 'video' ? (
              <span
                aria-hidden="true"
                className="absolute right-1.5 bottom-1.5 inline-flex h-5 items-center rounded-[5px] bg-photo-badge px-1.5 text-[12px] leading-none font-semibold text-white tabular-nums"
              >
                {size}
              </span>
            ) : null}
          </button>
        )
      })}
    </div>
  )
}

/** A few thumbnails, not to be pressed (the phone's preview). */
export function PreviewStrip({ items }: { items: readonly FreeSpaceCandidate[] }) {
  return (
    <div aria-hidden="true" className="grid grid-cols-4 gap-0.5 overflow-hidden rounded-[10px]">
      {items.slice(0, 8).map((item) => (
        <span key={item.id} className="relative aspect-square bg-photo-placeholder">
          {item.thumbnail ? (
            <img
              src={item.thumbnail}
              alt=""
              decoding="async"
              draggable={false}
              className="absolute inset-0 size-full object-cover"
            />
          ) : null}
        </span>
      ))}
    </div>
  )
}
