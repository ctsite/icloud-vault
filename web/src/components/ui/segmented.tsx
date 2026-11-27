import { ToggleGroup } from 'radix-ui'
import type { ReactNode } from 'react'

import { cn } from '@/lib/utils'

export interface SegmentedOption<T extends string> {
  value: T
  label: ReactNode
  /** Accessible name when the label is only an icon. */
  ariaLabel?: string
}

export interface SegmentedControlProps<T extends string> {
  value: T
  onValueChange: (value: T) => void
  options: readonly SegmentedOption<T>[]
  'aria-label'?: string
  'aria-labelledby'?: string
  className?: string
  /** Taller segments (36) for phone rows. */
  size?: 'default' | 'touch'
}

/** Two to four mutually exclusive options (tile size, status filter, theme). */
export function SegmentedControl<T extends string>({
  value,
  onValueChange,
  options,
  className,
  size = 'default',
  ...aria
}: SegmentedControlProps<T>) {
  return (
    <ToggleGroup.Root
      type="single"
      value={value}
      onValueChange={(next) => {
        // A segmented control always has one value; ignore attempts to clear it.
        if (next) onValueChange(next as T)
      }}
      className={cn('inline-flex gap-0.5 rounded-full bg-muted p-[3px]', className)}
      {...aria}
    >
      {options.map((option) => (
        <ToggleGroup.Item
          key={option.value}
          value={option.value}
          aria-label={option.ariaLabel}
          className={cn(
            'inline-flex h-[34px] min-w-10 items-center justify-center gap-1.5 rounded-full border-0 bg-transparent px-3.5',
            'text-[13.5px] font-medium whitespace-nowrap text-muted-foreground hover:text-foreground [&_svg:not([data-size])]:size-4',
            'data-[state=on]:bg-card data-[state=on]:font-semibold data-[state=on]:text-foreground data-[state=on]:shadow-e1',
            size === 'touch' && 'h-10',
          )}
        >
          {option.label}
        </ToggleGroup.Item>
      ))}
    </ToggleGroup.Root>
  )
}
