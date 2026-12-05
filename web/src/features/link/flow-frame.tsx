import { useEffect, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { ChevronLeftIcon, CloseIcon } from '@/components/icons/icons'
import { usePageTitle } from '@/components/shell/page-title'
import { Button } from '@/components/ui/button'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

export interface FlowFrameProps {
  /** The flow's name, in the header and the document title. */
  title: string
  /** 1-based; with `total`, "Step n of N" and the bars. Leave out for a flow of one step. */
  step?: number
  total?: number
  /** Back to the previous step; without it the header offers Cancel. */
  onBack?: () => void
  onCancel: () => void
  /** The step: its heading (h1) and controls. */
  children: ReactNode
  /** The step's main action; on phones fixed at the bottom. */
  primary?: ReactNode
  /** Another action next to the main one ("Dry run first"). */
  secondary?: ReactNode
  /** The phone's bottom bar has a line above it (the code step has none). */
  footerLine?: boolean
}

/**
 * A step flow on a full page without the navigation: a header with Back or
 * Cancel and "Step n of N", the step bars, the step, and its main action
 * (fixed at the bottom on phones, after the step on larger screens).
 */
export function FlowFrame({
  title,
  step,
  total,
  onBack,
  onCancel,
  children,
  primary,
  secondary,
  footerLine = true,
}: FlowFrameProps) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  usePageTitle(title)

  // On phones the action bar covers the bottom of the page: keep focused controls above it.
  useEffect(() => {
    if (desktop || !primary) return undefined
    const root = document.documentElement
    root.style.scrollPaddingBottom = '128px'
    return () => {
      root.style.scrollPaddingBottom = ''
    }
  }, [desktop, primary])

  const counter =
    step !== undefined && total !== undefined && total > 1
      ? t('Step {n} of {total}', { n: step, total })
      : null

  const bars =
    step !== undefined && total !== undefined && total > 1 ? (
      <div aria-hidden="true" className="flex gap-1.5">
        {Array.from({ length: total }, (_, index) => (
          <i
            // The bars are positional.
            key={index}
            className={cn('h-1 flex-1 rounded-full', index < step ? 'bg-primary' : 'bg-muted-2')}
          />
        ))}
      </div>
    ) : null

  if (desktop) {
    return (
      <div className="flex min-h-[calc(100dvh-var(--acting-bar))] flex-col items-center px-8">
        <div className="flex w-full max-w-[640px] flex-col gap-3 pt-6">
          <header className="flex min-h-10 items-center gap-2">
            {onBack ? (
              <Button variant="ghost" className="-ml-3 gap-1 pl-2" onClick={onBack}>
                <ChevronLeftIcon />
                {t('Back', { context: 'step' })}
              </Button>
            ) : null}
            <p className="flex-1 text-sm font-semibold">{title}</p>
            {counter ? (
              <p className="text-cap text-muted-foreground tabular-nums">{counter}</p>
            ) : null}
            <Button variant="ghost" className="-mr-3" onClick={onCancel}>
              {t('Cancel')}
            </Button>
          </header>
          {bars}
        </div>
        <main id="main" className="flex w-full max-w-[640px] flex-col gap-8 pt-9 pb-16">
          {children}
          {primary || secondary ? (
            <div className="flex flex-wrap items-center justify-end gap-3 border-t border-border pt-6">
              {secondary}
              {primary}
            </div>
          ) : null}
        </main>
      </div>
    )
  }

  return (
    <div className="flex min-h-[calc(100dvh-var(--acting-bar))] flex-col">
      <header className="flex items-center gap-1 pt-1.5 pr-3 pl-1">
        <Button
          variant="ghost"
          size="touch"
          aria-label={onBack ? t('Back', { context: 'step' }) : t('Cancel')}
          onClick={onBack ?? onCancel}
        >
          {onBack ? <ChevronLeftIcon size={24} /> : <CloseIcon size={24} />}
        </Button>
        <p className="flex-1 text-sm font-semibold">{title}</p>
        {counter ? <p className="text-cap text-muted-foreground tabular-nums">{counter}</p> : null}
      </header>
      {bars ? <div className="px-4 pt-2.5">{bars}</div> : null}
      <main
        id="main"
        className={cn('flex flex-1 flex-col gap-5 px-5 pt-6', primary ? 'pb-36' : 'pb-10')}
      >
        {children}
      </main>
      {primary ? (
        <div
          className={cn(
            'fixed inset-x-0 bottom-0 z-10 flex flex-col gap-1 bg-background px-4 pt-3 pb-[30px]',
            footerLine && 'border-t border-border',
          )}
        >
          {primary}
          {secondary}
        </div>
      ) : null}
    </div>
  )
}
