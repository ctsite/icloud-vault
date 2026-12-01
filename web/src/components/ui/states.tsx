import { useLayoutEffect, useRef, type ComponentProps, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { AlertCircleIcon } from '@/components/icons/icons'
import { alignSweeps, placeSweep } from '@/lib/sweep'
import { cn } from '@/lib/utils'

export interface StateProps {
  icon: ReactNode
  title: ReactNode
  children?: ReactNode
  /** At most one action. */
  action?: ReactNode
  className?: string
  /** Heading level for the title inside page regions. */
  as?: 'h1' | 'h2' | 'h3' | 'p'
}

/** Nothing here yet: an icon, one sentence on what is going on, one action. */
export function EmptyState({ icon, title, children, action, className, as = 'p' }: StateProps) {
  const Title = as
  return (
    <div
      className={cn(
        'flex flex-col items-center gap-2.5 rounded-xl border border-dashed border-input px-4 py-7 text-center',
        className,
      )}
    >
      <span className="grid size-12 place-items-center rounded-[14px] bg-muted [&>svg:not([data-size])]:size-6">
        {icon}
      </span>
      <Title className="text-sm font-semibold">{title}</Title>
      {children ? (
        <div className="max-w-[46ch] text-cap text-muted-foreground">{children}</div>
      ) : null}
      {action}
    </div>
  )
}

export interface ErrorStateProps extends Omit<StateProps, 'icon'> {
  icon?: ReactNode
  /** Technical details, collapsed under "Details". */
  details?: ReactNode
}

/** Something failed: what happened and what to do next; details are folded away. */
export function ErrorState({
  icon,
  title,
  children,
  action,
  details,
  className,
  as = 'p',
}: ErrorStateProps) {
  const { t } = useTranslation()
  const Title = as
  return (
    <div
      role="alert"
      className={cn(
        'flex flex-col items-center gap-2.5 rounded-xl bg-st-err-bg px-4 py-7 text-center',
        className,
      )}
    >
      <span className="grid size-12 place-items-center rounded-[14px] bg-card text-st-err [&>svg:not([data-size])]:size-6">
        {icon ?? <AlertCircleIcon />}
      </span>
      <Title className="text-sm font-semibold">{title}</Title>
      {children ? <div className="max-w-[46ch] text-cap">{children}</div> : null}
      {action}
      {details ? (
        <details className="w-full max-w-[52ch] text-left text-cap">
          <summary className="mx-auto w-fit cursor-pointer py-1 text-primary">
            {t('Details')}
          </summary>
          <div className="mt-2 rounded-lg border border-border bg-card p-3 mono break-words">
            {details}
          </div>
        </details>
      ) : null}
    </div>
  )
}

/**
 * A placeholder block while content loads, shaped like what will come. The
 * light that sweeps across every placeholder on the screen crosses it too
 * (one band for them all, src/lib/sweep.ts): something is still on its
 * way. Still when motion is reduced.
 */
export function Skeleton({ className, ...props }: ComponentProps<'div'>) {
  const ref = useRef<HTMLDivElement>(null)
  useLayoutEffect(() => {
    placeSweep(ref.current)
    alignSweeps(ref.current)
  }, [])
  return (
    <div
      ref={ref}
      aria-hidden="true"
      className={cn('sweep rounded-md bg-muted', className)}
      {...props}
    />
  )
}
