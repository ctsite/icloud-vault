import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { Progress } from './progress'

import { CheckIcon } from '@/components/icons/icons'
import { cn } from '@/lib/utils'

export interface StepBarStep {
  label: ReactNode
}

/**
 * The step header of first-run setup and freeing iCloud storage: one bar per
 * step with its name; done steps get a tick, the current one is bold.
 */
export function StepBar({
  steps,
  current,
  label,
  className,
  minWidth = 120,
}: {
  steps: readonly StepBarStep[]
  /** Index of the current step. */
  current: number
  label: string
  className?: string
  /** Narrowest a step may get before the bars wrap (120 in setup, 150 in longer flows). */
  minWidth?: 120 | 150
}) {
  const { t } = useTranslation()
  return (
    <ol
      aria-label={label}
      className={cn(
        'm-0 grid list-none gap-2 p-0',
        minWidth === 120
          ? 'grid-cols-[repeat(auto-fit,minmax(min(120px,100%),1fr))]'
          : 'grid-cols-[repeat(auto-fit,minmax(min(150px,100%),1fr))]',
        className,
      )}
    >
      {steps.map((step, index) => {
        const done = index < current
        const active = index === current
        return (
          <li
            // Steps are positional.
            key={index}
            aria-current={active ? 'step' : undefined}
            className="flex flex-col gap-1.5"
          >
            <Progress value={done || active ? 100 : 0} />
            <span
              className={cn(
                // Top-aligned, so the number stays on the first line of a label that wraps.
                'flex items-start gap-1 text-cap',
                done || active ? 'font-semibold' : 'text-muted-foreground',
              )}
            >
              {done ? (
                <>
                  <CheckIcon size={16} className="mt-0.5 flex-none text-st-ok" />
                  <span className="sr-only">{t('Done', { context: 'step' })}</span>
                </>
              ) : (
                <span className="tabular-nums">{index + 1}</span>
              )}
              <span>{step.label}</span>
            </span>
          </li>
        )
      })}
    </ol>
  )
}

export interface StepListStep {
  label: ReactNode
  /** A line under the label: size, time taken, file name. */
  detail?: ReactNode
  /** 0–100 while the current step reports progress. */
  progress?: number
}

/**
 * The ordered steps of a long operation (an upgrade): done steps are ticked
 * with their details, the current one is bold, later ones are muted.
 */
export function StepList({
  steps,
  current,
  label,
  className,
}: {
  steps: readonly StepListStep[]
  current: number
  label: string
  className?: string
}) {
  const { t } = useTranslation()
  return (
    <ol
      aria-label={label}
      className={cn(
        'm-0 flex list-none flex-col rounded-xl border border-border bg-card px-0 py-1.5',
        className,
      )}
    >
      {steps.map((step, index) => {
        const done = index < current
        const active = index === current
        return (
          <li
            // Steps are positional.
            key={index}
            aria-current={active ? 'step' : undefined}
            className="flex gap-3.5 px-5 py-3"
          >
            <span
              className={cn(
                'grid size-[26px] flex-none place-items-center rounded-full text-[12.5px] font-bold',
                done && 'bg-primary-soft text-primary-soft-foreground',
                active && 'bg-primary text-primary-foreground',
                !done && !active && 'bg-muted text-muted-foreground',
              )}
            >
              {done ? (
                <>
                  <CheckIcon size={16} strokeWidth={2.4} />
                  <span className="sr-only">{t('Done', { context: 'step' })}</span>
                </>
              ) : (
                <span className="tabular-nums">{index + 1}</span>
              )}
            </span>
            <div className="flex min-w-0 flex-1 flex-col gap-1 pt-0.5">
              <p
                className={cn(
                  'text-sm',
                  active && 'font-semibold',
                  !done && !active && 'text-muted-foreground',
                )}
              >
                {step.label}
              </p>
              {(done || active) && step.detail ? (
                <p className="text-cap text-muted-foreground tabular-nums">{step.detail}</p>
              ) : null}
              {active && step.progress !== undefined ? (
                <Progress value={step.progress} className="mt-1 max-w-[320px]" />
              ) : null}
            </div>
          </li>
        )
      })}
    </ol>
  )
}
