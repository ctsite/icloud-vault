import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { ChevronLeftIcon } from '@/components/icons/icons'
import { ProductMark } from '@/components/icons/product-mark'
import { usePageTitle } from '@/components/shell/page-title'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { StepBar } from '@/components/ui/stepper'
import { productName } from '@/i18n'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

import { useStepLabels, type Step } from './hooks'

export interface FlowFrameProps {
  /** The document title's page part. */
  title: string
  /** Desktop: the step bar's current step; null in the run and its result. */
  step: Step | null
  /** Desktop: what sits at the right of the header (Cancel, or the account). */
  headerEnd?: ReactNode
  /** Phone: the back button at the left of the header. */
  back?: { label: string; to?: string; onClick?: () => void }
  /** Phone: what sits at the right of the header instead of "Step n of 5". */
  phoneEnd?: ReactNode
  /** Phone: the bar fixed at the bottom (the step's main button). */
  phoneFooter?: ReactNode
  /** Narrow column for the run and its result. */
  narrow?: boolean
  children: ReactNode
}

/**
 * The flow's full page without the navigation: the product and the flow's
 * name at the top with Cancel on the right (desktop), or a back button and
 * "Step n of 5" (phone); then the step bar and the step.
 */
export function FlowFrame({
  title,
  step,
  headerEnd,
  back,
  phoneEnd,
  phoneFooter,
  narrow = false,
  children,
}: FlowFrameProps) {
  const { t } = useTranslation()
  usePageTitle(title)
  const desktop = useIsDesktop()
  const steps = useStepLabels()
  const flowName = t('Free up iCloud storage')
  if (desktop) {
    return (
      <div className="flex min-h-[calc(100dvh-var(--acting-bar))] flex-col">
        <header className="border-b border-border bg-card">
          <div className="mx-auto flex w-full max-w-[1240px] flex-wrap items-center gap-x-4 gap-y-2 px-6 py-3">
            <span className="flex items-center gap-2.5 text-[16px] font-semibold tracking-[-0.005em] whitespace-nowrap">
              <ProductMark size={28} />
              {productName}
            </span>
            <span aria-hidden="true" className="h-6 w-px bg-border" />
            <p className="text-md">{flowName}</p>
            <div className="ml-auto flex items-center">{headerEnd}</div>
          </div>
        </header>
        <main
          id="main"
          className={cn(
            'mx-auto flex w-full flex-col gap-6 px-6',
            narrow ? 'max-w-[760px] pt-10 pb-14' : 'max-w-[1240px] pt-6 pb-12',
          )}
        >
          {step !== null ? (
            <StepBar steps={steps} current={step} label={t('Steps')} minWidth={120} />
          ) : null}
          {children}
        </main>
      </div>
    )
  }
  return (
    <div className="flex min-h-[calc(100dvh-var(--acting-bar))] flex-col">
      <header className="flex items-center gap-1 pt-1.5 pr-4 pl-1">
        {back ? (
          back.to ? (
            <Button variant="ghost" size="touch" asChild>
              <Link to={back.to} aria-label={back.label}>
                <ChevronLeftIcon size={24} />
              </Link>
            </Button>
          ) : (
            <Button variant="ghost" size="touch" aria-label={back.label} onClick={back.onClick}>
              <ChevronLeftIcon size={24} />
            </Button>
          )
        ) : (
          <span className="w-3" />
        )}
        <p className="min-w-0 flex-1 text-sm font-semibold">{flowName}</p>
        {phoneEnd ??
          (step !== null ? (
            <p className="text-cap text-muted-foreground tabular-nums">
              {t('Step {n} of {total}', { n: step + 1, total: steps.length })}
            </p>
          ) : null)}
      </header>
      {step !== null ? (
        <div aria-hidden="true" className="flex gap-1.5 px-4 pt-2.5">
          {steps.map((_, index) => (
            <i
              // Steps are positional.
              key={index}
              className={cn('h-1 flex-1 rounded-full', index <= step ? 'bg-primary' : 'bg-muted-2')}
            />
          ))}
        </div>
      ) : null}
      <main
        id="main"
        className={cn('flex w-full flex-1 flex-col gap-5 px-4 pt-5', phoneFooter ? 'pb-0' : 'pb-8')}
      >
        {children}
        {phoneFooter ? (
          // The step's main button, at the bottom where the thumb is.
          <div className="sticky bottom-0 z-10 -mx-4 mt-auto flex flex-col gap-2 border-t border-border bg-background px-4 pt-3 pb-[max(20px,env(safe-area-inset-bottom))]">
            {phoneFooter}
          </div>
        ) : null}
      </main>
    </div>
  )
}

/** The account a run belongs to, at the right of the header. */
export function AccountBadge({ name }: { name: string }) {
  return <Badge className="max-w-[50vw] truncate">{name}</Badge>
}
