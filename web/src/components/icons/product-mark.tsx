import { cn } from '@/lib/utils'

export interface ProductMarkProps {
  /** Rendered size in px. */
  size?: number
  className?: string
  /** A text alternative; the mark is decorative next to the product name. */
  label?: string
  /** The turning dial shown while an upgrade runs (the only continuous animation). */
  busy?: boolean
}

/**
 * The product mark: a rounded square with a safe dial (ring, a tick at the top,
 * a centre point), which also reads as a lens. Never an Apple cloud or apple.
 */
export function ProductMark({ size = 28, className, label, busy = false }: ProductMarkProps) {
  const a11y = label ? { role: 'img', 'aria-label': label } : { 'aria-hidden': true as const }
  return (
    <svg
      viewBox="0 0 32 32"
      width={size}
      height={size}
      className={cn('shrink-0', className)}
      {...a11y}
    >
      <image href="/favicon.svg" width="32" height="32" />
      {busy && (
        <path
          className="mark-dial-spin"
          d="M16 3.3a12.7 12.7 0 0 1 12.7 12.7"
          fill="none"
          stroke="#d8fff3"
          strokeWidth="1.4"
          strokeLinecap="round"
        />
      )}
    </svg>
  )
}
