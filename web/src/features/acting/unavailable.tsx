import type { ReactNode } from 'react'

import { ActingIcon } from './acting-icon'
import { ReturnButton } from './acting-bar'

import { LockIcon } from '@/components/icons/icons'
import { cn } from '@/lib/utils'

/**
 * A whole page or section that is not available while the super
 * administrator is signed in as someone: what it is, why, where to do it
 * instead, and the way back. Kept where the page is, not hidden.
 */
export function ActingBlock({
  title,
  headingLevel = 'h2',
  children,
  className,
}: {
  title: string
  headingLevel?: 'h1' | 'h2' | 'h3'
  children: ReactNode
  className?: string
}) {
  const Heading = headingLevel
  return (
    <section
      className={cn(
        'flex flex-col items-center gap-3.5 rounded-xl border border-border bg-card px-8 py-10 text-center max-md:px-5',
        className,
      )}
    >
      <span className="inline-grid size-14 place-items-center rounded-2xl bg-muted">
        <LockIcon size={28} />
      </span>
      <Heading className="text-lg">{title}</Heading>
      <div className="flex max-w-[520px] flex-col gap-2 text-sm [&>p:first-child]:text-muted-foreground">
        {children}
      </div>
      <ReturnButton className="rounded-full max-md:h-11" />
    </section>
  )
}

/** One row of a list that is not available while signed in as someone, with the way back. */
export function ActingRow({
  title,
  children,
  className,
}: {
  title: string
  children: ReactNode
  className?: string
}) {
  return (
    <div className={cn('flex flex-wrap items-start gap-3 px-4 py-3.5', className)}>
      <span className="inline-grid size-9 shrink-0 place-items-center rounded-[10px] bg-muted">
        <ActingIcon size={18} />
      </span>
      <div className="flex min-w-0 flex-[1_1_220px] flex-col gap-0.5">
        <p className="text-sm font-semibold">{title}</p>
        <p className="text-cap text-muted-foreground">{children}</p>
      </div>
      <ReturnButton size="sm" className="shrink-0 self-center rounded-full" />
    </div>
  )
}
