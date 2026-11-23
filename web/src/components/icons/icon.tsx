import type { ReactNode, SVGProps } from 'react'

import { cn } from '@/lib/utils'

export type IconSize = 12 | 14 | 16 | 18 | 20 | 24 | 28 | 32 | 40

export interface IconProps extends Omit<SVGProps<SVGSVGElement>, 'children'> {
  /** Rendered size in px (the drawing is always on a 24-unit grid). Default 20. */
  size?: IconSize
  /**
   * A text alternative. Icons are decorative by default (`aria-hidden`); give
   * a label only when the icon alone carries meaning.
   */
  label?: string
}

/** Larger icons get a thinner stroke so the line weight stays even. */
function strokeFor(size: IconSize): number {
  if (size >= 40) return 1.4
  if (size >= 28) return 1.6
  return 1.75
}

const sizeClass: Record<IconSize, string> = {
  12: 'size-3',
  14: 'size-3.5',
  16: 'size-4',
  18: 'size-[18px]',
  20: 'size-5',
  24: 'size-6',
  28: 'size-7',
  32: 'size-8',
  40: 'size-10',
}

export function Svg({
  size: explicitSize,
  label,
  className,
  children,
  strokeWidth,
  ...rest
}: IconProps & { children: ReactNode }) {
  const size = explicitSize ?? 20
  return (
    <svg
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={strokeWidth ?? strokeFor(size)}
      strokeLinecap="round"
      strokeLinejoin="round"
      focusable="false"
      className={cn('shrink-0', sizeClass[size], className)}
      // Containers (buttons, chips) resize icons that were not given a size.
      data-size={explicitSize}
      {...(label ? { role: 'img', 'aria-label': label } : { 'aria-hidden': true })}
      {...rest}
    >
      {children}
    </svg>
  )
}

interface IconOptions {
  strokeWidth?: number
  /** Filled shape instead of a line (the play triangle). */
  solid?: boolean
  dash?: string
}

export type IconComponent = ((props: IconProps) => ReactNode) & { displayName: string }

export function createIcon(name: string, d: string, options: IconOptions = {}): IconComponent {
  function Icon(props: IconProps) {
    return (
      <Svg
        strokeWidth={options.strokeWidth}
        {...(options.solid ? { fill: 'currentColor', stroke: 'none' } : {})}
        {...props}
      >
        <path d={d} strokeDasharray={options.dash} />
      </Svg>
    )
  }
  Icon.displayName = `${name}Icon`
  return Icon
}
