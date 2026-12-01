/**
 * One tile of the grid: the thumbnail over its dominant colour (so nothing
 * moves when it arrives), and the markers for videos, Live Photos, bursts
 * and favourites. Outside selection mode it is a link to the viewer; in
 * selection mode a toggle button. Items no longer in iCloud look exactly
 * like the others. The grid handles every event for all tiles at once.
 *
 * A thumbnail fades in from the colour once it has loaded (the `thumb`
 * class; the grid hears every load and calls `showThumb`); one this page
 * has shown before, or one already in the browser's memory, is there at
 * once (scrolling back, back from the viewer, entering selection mode).
 */
import { memo } from 'react'

import type { AssetSummary } from '@/api/types'
import { BurstIcon, CheckIcon, HeartIcon, LivePhotoIcon, PlayIcon } from '@/components/icons/icons'
import { cn } from '@/lib/utils'

import { duration } from './format'
import { thumbShown, whenComplete } from './thumbs'

export interface TileProps {
  item: AssetSummary
  /** Absolute index in the list. */
  index: number
  href: string
  label: string
  x: number
  width: number
  height: number
  selecting: boolean
  selected: boolean
  /** The grid's one tab stop. */
  focusable: boolean
  /** Thumbnails are requested only once a fling slows down. */
  images: boolean
  /** Phones: square cells without rounding, smaller markers. */
  compact: boolean
  /** A label in the bottom-right corner, in place of a video's length (the grid's `corner`). */
  corner?: string | null
}

function srcSet(thumb: NonNullable<AssetSummary['thumb']>): string {
  return thumb.widths.map((w) => `${thumb.url}?w=${w} ${w}w`).join(', ')
}

export const Tile = memo(function Tile({
  item,
  index,
  href,
  label,
  x,
  width,
  height,
  selecting,
  selected,
  focusable,
  images,
  compact,
  corner = null,
}: TileProps) {
  const live = item.flags.includes('live')
  const burst = item.flags.includes('burst')
  const marker = compact ? 'left-1 top-1 size-5' : 'left-1.5 top-1.5 size-[22px]'
  const src = item.thumb ? `${item.thumb.url}?w=${item.thumb.widths[0] ?? 320}` : ''
  const inner = (
    <>
      {images && item.thumb ? (
        <img
          ref={whenComplete}
          src={src}
          srcSet={srcSet(item.thumb)}
          sizes={`${width}px`}
          alt=""
          decoding="async"
          draggable={false}
          data-shown={thumbShown(src) ? 'instant' : undefined}
          className="thumb pointer-events-none absolute inset-0 size-full object-cover"
        />
      ) : null}
      {!selecting && (live || burst) ? (
        <span
          aria-hidden="true"
          className={cn(
            'absolute inline-grid place-items-center rounded-[6px] bg-photo-badge/85 text-white',
            marker,
          )}
        >
          {live ? (
            <LivePhotoIcon size={14} strokeWidth={2} />
          ) : (
            <BurstIcon size={14} strokeWidth={2} />
          )}
        </span>
      ) : null}
      {item.favorite ? (
        <span
          aria-hidden="true"
          className={cn(
            'absolute inline-flex text-white drop-shadow-[0_1px_2px_rgba(0,0,0,0.5)]',
            compact ? 'bottom-1 left-1' : 'bottom-1.5 left-1.5',
          )}
        >
          <HeartIcon size={compact ? 14 : 16} className="fill-white" strokeWidth={1.5} />
        </span>
      ) : null}
      {corner !== null || (item.kind === 'video' && item.durationMs !== null) ? (
        <span
          aria-hidden="true"
          className={cn(
            'absolute inline-flex items-center gap-1 rounded-[5px] bg-photo-badge text-[12px] leading-none font-semibold whitespace-nowrap text-white tabular-nums',
            compact ? 'right-1 bottom-1 h-[18px] px-[5px]' : 'right-1.5 bottom-1.5 h-5 px-1.5',
          )}
        >
          {corner ?? (
            <>
              {compact ? null : <PlayIcon size={12} />}
              {duration(item.durationMs ?? 0)}
            </>
          )}
        </span>
      ) : null}
      <span
        aria-hidden="true"
        className={cn(
          'pointer-events-none absolute inset-0',
          selected && 'bg-white/15 shadow-[inset_0_0_0_3px_var(--primary)] dark:bg-black/20',
        )}
      />
      <span
        aria-hidden="true"
        data-check=""
        className={cn(
          'absolute top-2 left-2 grid size-6 place-items-center rounded-full border-2 shadow-[0_1px_3px_rgba(0,0,0,0.35)]',
          selected
            ? 'border-primary bg-primary text-primary-foreground'
            : 'border-white bg-photo-badge/40 text-transparent',
          !selecting &&
            'pointer-events-none opacity-0 [@media(hover:hover)]:group-hover:pointer-events-auto [@media(hover:hover)]:group-hover:opacity-100',
        )}
      >
        <CheckIcon size={14} strokeWidth={2.6} />
      </span>
    </>
  )
  const className = cn(
    'tile group absolute top-0 block overflow-hidden border-0 p-0 select-none',
    'focus-visible:z-10 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring',
    compact ? 'rounded-none' : 'rounded-photo',
  )
  const style = { left: x, width, height, backgroundColor: item.color }
  if (selecting) {
    return (
      <button
        type="button"
        data-index={index}
        aria-pressed={selected}
        aria-label={label}
        tabIndex={focusable ? 0 : -1}
        className={className}
        style={style}
      >
        {inner}
      </button>
    )
  }
  return (
    <a
      href={href}
      data-index={index}
      aria-label={label}
      tabIndex={focusable ? 0 : -1}
      draggable={false}
      className={className}
      style={style}
    >
      {inner}
    </a>
  )
})
