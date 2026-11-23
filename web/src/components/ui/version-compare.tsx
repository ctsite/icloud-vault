import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { Badge } from './badge'

import { ArrowRightIcon } from '@/components/icons/icons'
import { cn } from '@/lib/utils'

export interface VersionCompareProps {
  current: string
  /** "Built on …" under the current version. */
  currentNote?: ReactNode
  next: string
  /** Release date and the one-line summary under the new version. */
  nextNote?: ReactNode
  /** "Stable" or "Preview". */
  channel?: ReactNode
  /** One row (phones): 32 px numbers instead of 56. */
  compact?: boolean
  className?: string
}

/**
 * The version comparison on About and updates (and the QTS page): the numbers
 * are the subject. Current version in the secondary colour, the new one in the
 * foreground colour, a brand-coloured arrow between them.
 */
export function VersionCompare({
  current,
  currentNote,
  next,
  nextNote,
  channel,
  compact = false,
  className,
}: VersionCompareProps) {
  const { t } = useTranslation()
  if (compact) {
    return (
      <section
        aria-label={t('version.label')}
        className={cn(
          'flex items-stretch overflow-hidden rounded-xl border border-border bg-card',
          className,
        )}
      >
        <div className="flex flex-1 flex-col gap-0.5 bg-muted px-4 pt-4 pb-3.5">
          <p className="text-cap text-muted-foreground">{t('version.current')}</p>
          <p className="text-[32px] leading-10 font-medium tabular-nums text-muted-foreground">
            {current}
          </p>
        </div>
        <div aria-hidden="true" className="relative w-0 flex-none">
          <span className="absolute top-1/2 -left-4 -mt-4 grid size-8 place-items-center rounded-full border border-border bg-card text-primary">
            <ArrowRightIcon size={16} />
          </span>
        </div>
        <div className="flex flex-1 flex-col gap-0.5 px-4 pt-4 pb-3.5 pl-6">
          <p className="text-cap font-semibold text-primary">{t('version.new')}</p>
          <p className="text-[32px] leading-10 font-semibold tabular-nums">{next}</p>
          {nextNote ? (
            <p className="text-cap text-muted-foreground tabular-nums">{nextNote}</p>
          ) : null}
        </div>
      </section>
    )
  }
  return (
    <div className={cn('flex flex-wrap items-stretch', className)}>
      <div className="flex flex-[1_1_220px] flex-col gap-1.5 bg-muted px-7 py-[26px]">
        <p className="text-cap text-muted-foreground">{t('version.current')}</p>
        <p className="text-[56px] leading-[60px] font-medium tracking-[-0.02em] tabular-nums text-muted-foreground">
          {current}
        </p>
        {currentNote ? (
          <p className="text-cap text-muted-foreground tabular-nums">{currentNote}</p>
        ) : null}
      </div>
      <div
        aria-hidden="true"
        className="grid flex-[0_0_56px] place-items-center bg-[linear-gradient(90deg,var(--muted)_50%,var(--card)_50%)]"
      >
        <span className="grid size-10 place-items-center rounded-full border border-border bg-card text-primary">
          <ArrowRightIcon />
        </span>
      </div>
      <div className="flex flex-[2_1_280px] flex-col gap-1.5 bg-card px-7 py-[26px]">
        <p className="flex items-center gap-2 text-cap">
          <span className="font-semibold text-primary">{t('version.new')}</span>
          {channel ? <Badge>{channel}</Badge> : null}
        </p>
        <p className="text-[56px] leading-[60px] font-semibold tracking-[-0.02em] tabular-nums">
          {next}
        </p>
        {nextNote ? (
          <p className="text-cap text-muted-foreground tabular-nums">{nextNote}</p>
        ) : null}
      </div>
    </div>
  )
}
