import type { ComponentProps } from 'react'

import { cn } from '@/lib/utils'

export interface ChipProps extends ComponentProps<'button'> {
  /** Selected chips are inverted (foreground background). */
  pressed?: boolean
  size?: 'default' | 'lg'
  /** Leaves room for a leading avatar. */
  withAvatar?: boolean
}

/** Account filter on the timeline, applied search conditions (removable). */
export function Chip({
  pressed,
  size = 'default',
  withAvatar,
  className,
  type,
  ...props
}: ChipProps) {
  return (
    <button
      type={type ?? 'button'}
      aria-pressed={pressed}
      className={cn(
        'inline-flex h-8 items-center gap-1.5 rounded-full border border-border bg-card px-3',
        'text-[13.5px] font-medium whitespace-nowrap text-foreground [&_svg:not([data-size])]:size-4',
        'aria-pressed:border-foreground aria-pressed:bg-foreground aria-pressed:text-background',
        size === 'lg' && 'h-10 px-3.5 text-[14.5px]',
        withAvatar && 'pl-1',
        className,
      )}
      {...props}
    />
  )
}
