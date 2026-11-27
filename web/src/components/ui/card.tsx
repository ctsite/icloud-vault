import type { ComponentProps } from 'react'

import { cn } from '@/lib/utils'

/** A surface with a 1 px border and no shadow; only floating things have shadows. */
export function Card({ className, ...props }: ComponentProps<'div'>) {
  return <div className={cn('rounded-2xl border border-border bg-card', className)} {...props} />
}
