import type { ComponentProps } from 'react'

import type { Tone } from './status'

import { cn } from '@/lib/utils'

const fill: Record<Exclude<Tone, 'off'> | 'brand', string> = {
  brand: 'bg-primary',
  ok: 'bg-primary',
  sync: 'bg-st-sync-dot',
  warn: 'bg-st-warn-dot',
  err: 'bg-st-err-dot',
}

export interface ProgressProps extends Omit<ComponentProps<'div'>, 'children'> {
  /** 0–100. */
  value: number
  tone?: keyof typeof fill
  size?: 'default' | 'lg'
  /** Accessible name; omit when the bar is decorative (aria-hidden). */
  label?: string
  /** Read out instead of the percentage, e.g. "1,284 / 3,208". */
  valueText?: string
}

/** A 6 px bar (8 px large) on the muted track. */
export function Progress({
  value,
  tone = 'brand',
  size = 'default',
  label,
  valueText,
  className,
  ...props
}: ProgressProps) {
  const clamped = Math.max(0, Math.min(100, value))
  const a11y = label
    ? {
        role: 'progressbar',
        'aria-label': label,
        'aria-valuemin': 0,
        'aria-valuemax': 100,
        'aria-valuenow': Math.round(clamped),
        ...(valueText ? { 'aria-valuetext': valueText } : {}),
      }
    : { 'aria-hidden': true as const }
  return (
    <div
      className={cn(
        'overflow-hidden rounded-full bg-muted-2',
        size === 'lg' ? 'h-2' : 'h-1.5',
        className,
      )}
      {...a11y}
      {...props}
    >
      <ProgressFill value={clamped} className={fill[tone]} />
    </div>
  )
}

/**
 * The filled part. React applies `style` through the CSSOM, which a policy
 * with style-src 'self' allows (only style attributes in markup are blocked).
 */
function ProgressFill({ value, className }: { value: number; className: string }) {
  return (
    <span
      className={cn('block h-full rounded-[inherit]', className)}
      style={{ width: `${value}%` }}
    />
  )
}
