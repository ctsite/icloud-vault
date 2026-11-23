import type { ComponentProps } from 'react'

import { cn } from '@/lib/utils'

export interface BadgeProps extends ComponentProps<'span'> {
  variant?: 'default' | 'brand' | 'solid'
}

/** Roles, scopes, channels: a small square label. */
export function Badge({ variant = 'default', className, ...props }: BadgeProps) {
  return (
    <span
      className={cn(
        'inline-flex h-[22px] items-center gap-1 rounded-md border px-2 text-[12px] leading-none font-semibold whitespace-nowrap',
        variant === 'default' && 'border-border bg-card text-muted-foreground',
        variant === 'brand' && 'border-transparent bg-primary-soft text-primary-soft-foreground',
        variant === 'solid' && 'border-transparent bg-foreground text-background',
        className,
      )}
      {...props}
    />
  )
}

/** A number that needs attention (the error dot colour), or a neutral one. */
export function Count({
  variant = 'attention',
  className,
  ...props
}: ComponentProps<'span'> & { variant?: 'attention' | 'soft' }) {
  return (
    <span
      className={cn(
        'inline-grid h-5 min-w-5 place-items-center rounded-full px-1.5 text-[11.5px] leading-none font-bold tabular-nums',
        variant === 'attention'
          ? 'bg-st-err-dot text-count-foreground'
          : 'bg-muted-2 text-foreground',
        className,
      )}
      {...props}
    />
  )
}
