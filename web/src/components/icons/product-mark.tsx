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
  if (busy) {
    return (
      <svg
        viewBox="0 0 96 96"
        width={size}
        height={size}
        className={cn('shrink-0', className)}
        {...a11y}
      >
        <rect width="96" height="96" rx="27" className="fill-primary" />
        <circle
          cx="48"
          cy="48"
          r="25"
          fill="none"
          strokeWidth="6"
          opacity="0.3"
          className="stroke-primary-foreground"
        />
        <g className="mark-dial-spin">
          <path
            d="M48 23a25 25 0 0 1 25 25"
            fill="none"
            strokeWidth="6"
            strokeLinecap="round"
            className="stroke-primary-foreground"
          />
          <path
            d="M48 23v12"
            strokeWidth="6"
            strokeLinecap="round"
            className="stroke-primary-foreground"
          />
        </g>
        <circle cx="48" cy="48" r="7.5" className="fill-primary-foreground" />
      </svg>
    )
  }
  return (
    <svg
      viewBox="0 0 32 32"
      width={size}
      height={size}
      className={cn('shrink-0', className)}
      {...a11y}
    >
      <rect width="32" height="32" rx="9" className="fill-primary" />
      <circle
        cx="16"
        cy="16"
        r="8.5"
        fill="none"
        strokeWidth="2.2"
        className="stroke-primary-foreground"
      />
      <path
        d="M16 7.5v4.2"
        strokeWidth="2.2"
        strokeLinecap="round"
        className="stroke-primary-foreground"
      />
      <circle cx="16" cy="16" r="2.6" className="fill-primary-foreground" />
    </svg>
  )
}
