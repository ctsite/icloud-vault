import type { ComponentProps, ReactNode } from 'react'

import { cn } from '@/lib/utils'

/** A native checkbox in the brand colour (lists, multi-select, filters, "I understand"). */
export function Checkbox({ className, ...props }: Omit<ComponentProps<'input'>, 'type'>) {
  return (
    <input
      type="checkbox"
      className={cn('m-0 size-[18px] shrink-0 accent-primary', className)}
      {...props}
    />
  )
}

/** A checkbox with its label; the whole row is the target. */
export function CheckboxLabel({
  children,
  className,
  ...props
}: Omit<ComponentProps<'input'>, 'type'> & { children: ReactNode }) {
  return (
    <label className={cn('inline-flex min-h-11 items-center gap-2.5 md:min-h-8', className)}>
      <Checkbox {...props} />
      <span>{children}</span>
    </label>
  )
}

export interface RadioCardProps extends Omit<ComponentProps<'input'>, 'type' | 'title'> {
  title: ReactNode
  description?: ReactNode
}

/** A choice as a card: native radio, title and a line of detail. */
export function RadioCard({ title, description, className, checked, ...props }: RadioCardProps) {
  return (
    <label
      className={cn(
        'flex cursor-pointer items-start gap-3 rounded-xl border border-border bg-card px-4 py-3.5',
        'has-checked:border-primary has-checked:shadow-[0_0_0_1px_var(--primary)]',
        'has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-ring',
        className,
      )}
    >
      <input
        type="radio"
        checked={checked}
        className="mt-[3px] size-[18px] shrink-0 accent-primary focus-visible:outline-none"
        {...props}
      />
      <span className="flex min-w-0 flex-col">
        <span className="text-sm font-semibold">{title}</span>
        {description ? <span className="text-cap text-muted-foreground">{description}</span> : null}
      </span>
    </label>
  )
}
