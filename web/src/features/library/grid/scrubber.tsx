/**
 * The month scrubber: on desktops a rail beside the grid with the years and
 * a tick for each month, the current month in a pill; on phones a drag
 * handle on the right edge. Dragging (or the arrow keys: a month, Page Up and
 * Page Down: a year) jumps through the list; the place comes from the
 * bucket counts, so it works before anything there has loaded.
 */
import { useEffect, useRef, useState, type KeyboardEvent, type PointerEvent } from 'react'
import { useTranslation } from 'react-i18next'

import type { Language } from '@/api/types'
import { ChevronsUpDownIcon } from '@/components/icons/icons'
import { buttonVariants } from '@/components/ui/button'
import { cn } from '@/lib/utils'

import { monthTitle } from './format'
import { monthAt, type MonthMark } from './model'

export interface ScrubberProps {
  variant: 'rail' | 'handle'
  months: readonly MonthMark[]
  /** The grid's height. */
  total: number
  /** The window over the grid now: its top in grid coordinates, and its height. */
  view: () => { top: number; height: number }
  onJump: (month: MonthMark, y: number) => void
  language: Language
}

function useViewTop(view: ScrubberProps['view']): { top: number; height: number } {
  const [now, setNow] = useState(() => view())
  useEffect(() => {
    let frame = 0
    const update = () => {
      cancelAnimationFrame(frame)
      frame = requestAnimationFrame(() => {
        const next = view()
        setNow((prev) =>
          Math.abs(prev.top - next.top) < 2 && prev.height === next.height ? prev : next,
        )
      })
    }
    update()
    window.addEventListener('scroll', update, { passive: true })
    window.addEventListener('resize', update)
    return () => {
      cancelAnimationFrame(frame)
      window.removeEventListener('scroll', update)
      window.removeEventListener('resize', update)
    }
  }, [view])
  return now
}

export function Scrubber({ variant, months, total, view, onJump, language }: ScrubberProps) {
  const { t } = useTranslation()
  const track = useRef<HTMLDivElement>(null)
  const [trackHeight, setTrackHeight] = useState(0)
  const [dragging, setDragging] = useState(false)
  const now = useViewTop(view)
  const range = Math.max(1, total - now.height)
  const fraction = Math.min(1, Math.max(0, now.top / range))
  const current = monthAt(months, Math.max(0, now.top))
  const currentMonth = months[current]

  useEffect(() => {
    const element = track.current
    if (!element) return
    const observer = new ResizeObserver(() => setTrackHeight(element.clientHeight))
    observer.observe(element)
    setTrackHeight(element.clientHeight)
    return () => observer.disconnect()
  }, [])

  const jumpToFraction = (f: number) => {
    const y = Math.min(1, Math.max(0, f)) * range
    const month = months[monthAt(months, y)]
    if (month) onJump(month, y)
  }
  // On phones the handle starts below the page's heading and notices, over the first rows of photos.
  const offset =
    variant === 'handle' ? Math.min(Math.max(0, trackHeight - 44), Math.max(0, -now.top + 104)) : 0
  const fromPointer = (event: PointerEvent<HTMLElement>) => {
    const element = track.current
    if (!element) return
    const rect = element.getBoundingClientRect()
    const pill = variant === 'handle' ? 44 : 26
    jumpToFraction(
      (event.clientY - rect.top - offset - pill / 2) / Math.max(1, rect.height - offset - pill),
    )
  }
  const jumpToMonth = (index: number) => {
    const target = months[Math.min(months.length - 1, Math.max(0, index))]
    if (target) onJump(target, target.y)
  }
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const steps: Record<string, number> = {
      ArrowDown: 1,
      ArrowRight: 1,
      ArrowUp: -1,
      ArrowLeft: -1,
      PageDown: 12,
      PageUp: -12,
    }
    let target: number | null = null
    if (event.key in steps) target = current + (steps[event.key] ?? 0)
    if (event.key === 'Home') target = 0
    if (event.key === 'End') target = months.length - 1
    if (target === null) return
    event.preventDefault()
    jumpToMonth(target)
  }
  const pointerHandlers = {
    onPointerDown: (event: PointerEvent<HTMLElement>) => {
      if (event.button !== 0) return
      event.preventDefault()
      event.currentTarget.setPointerCapture(event.pointerId)
      setDragging(true)
      fromPointer(event)
    },
    onPointerMove: (event: PointerEvent<HTMLElement>) => {
      if (dragging) fromPointer(event)
    },
    onPointerUp: (event: PointerEvent<HTMLElement>) => {
      if (event.currentTarget.hasPointerCapture(event.pointerId)) {
        event.currentTarget.releasePointerCapture(event.pointerId)
      }
      setDragging(false)
    },
    onPointerCancel: () => setDragging(false),
  }
  const label = currentMonth ? monthTitle(currentMonth.key, language) : ''
  const slider = {
    role: 'slider',
    tabIndex: 0,
    'aria-label': t('Jump to a month'),
    'aria-orientation': 'vertical' as const,
    'aria-valuemin': 0,
    'aria-valuemax': Math.max(0, months.length - 1),
    'aria-valuenow': current,
    'aria-valuetext': label,
    onKeyDown,
  }

  if (variant === 'handle') {
    const pillTop = offset + fraction * Math.max(0, trackHeight - offset - 44)
    return (
      <div
        ref={track}
        className="pointer-events-none fixed top-[72px] right-1.5 bottom-[calc(96px+env(safe-area-inset-bottom))] z-30 w-0"
      >
        <div
          {...slider}
          {...pointerHandlers}
          className={cn(
            buttonVariants({ variant: 'soft' }),
            // Inverted like the desktop rail's pill, and opaque enough to read over any photo.
            'pointer-events-auto absolute right-0 h-11 touch-none gap-1.5 rounded-full bg-foreground/85 pr-3 pl-2.5 text-[13px] text-background tabular-nums shadow-e2 backdrop-blur-[10px]',
            'focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring',
          )}
          style={{ top: pillTop }}
        >
          <ChevronsUpDownIcon size={16} />
          <span aria-hidden="true">{label}</span>
        </div>
      </div>
    )
  }

  // Desktop rail: years where they start, a tick per month, thinned where they crowd.
  const usable = Math.max(1, trackHeight - 26)
  const marks: { key: string; top: number; year: string | null; major: boolean }[] = []
  let lastTick = -10
  let lastYear = -100
  months.forEach((month, i) => {
    const top = 13 + Math.min(1, month.y / range) * usable
    const year = month.key.slice(0, 4)
    const newYear = i === 0 || months[i - 1]?.key.slice(0, 4) !== year
    if (newYear && i > 0 && top - lastYear >= 22) {
      marks.push({ key: month.key, top, year, major: true })
      lastYear = top
      lastTick = top
      return
    }
    if (top - lastTick >= 5) {
      marks.push({
        key: month.key,
        top,
        year: null,
        major: month.key.endsWith('-01') || month.key.endsWith('-07'),
      })
      lastTick = top
    }
  })
  const pillTop = fraction * usable
  return (
    <div className="sticky top-[calc(16px+var(--acting-bar))] h-[calc(100dvh-32px-var(--acting-bar))] w-[72px] shrink-0 self-start">
      <div
        ref={track}
        {...slider}
        {...pointerHandlers}
        className="relative size-full cursor-ns-resize touch-none rounded-lg text-[12px] leading-4 text-faint-foreground tabular-nums select-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-ring"
      >
        {marks.map((mark) =>
          mark.year ? (
            <span
              key={mark.key}
              aria-hidden="true"
              className="absolute right-0 -translate-y-1/2 font-semibold text-muted-foreground"
              style={{ top: mark.top }}
            >
              {mark.year}
            </span>
          ) : (
            <span
              key={mark.key}
              aria-hidden="true"
              className={cn(
                'absolute right-0 h-px bg-input',
                mark.major ? 'w-4' : 'w-2.5 opacity-70',
              )}
              style={{ top: mark.top }}
            />
          ),
        )}
        <span
          aria-hidden="true"
          className="absolute right-0 inline-flex h-[26px] items-center rounded-full bg-foreground px-2.5 text-[12.5px] font-semibold whitespace-nowrap text-background shadow-e2"
          style={{ top: pillTop }}
        >
          {label}
        </span>
      </div>
    </div>
  )
}
