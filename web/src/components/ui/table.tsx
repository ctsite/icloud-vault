import type { ComponentProps, ReactNode } from 'react'

import { cn } from '@/lib/utils'

/**
 * Tables: header 13 px secondary colour, rows about 64 high, numbers right
 * aligned. A wide table scrolls sideways inside its own container (never the
 * page); on phones, lists that matter get a card layout instead (see CardList).
 */
export function TableScroll({
  label,
  className,
  children,
  ...props
}: ComponentProps<'div'> & { label: string }) {
  return (
    <div
      role="region"
      aria-label={label}
      // Focusable so keyboard users can scroll it sideways (axe: scrollable-region-focusable).
      // eslint-disable-next-line jsx-a11y-x/no-noninteractive-tabindex
      tabIndex={0}
      className={cn('overflow-x-auto', className)}
      {...props}
    >
      {children}
    </div>
  )
}

export function Table({ className, ...props }: ComponentProps<'table'>) {
  return (
    <table className={cn('w-full border-collapse text-[14px] leading-5', className)} {...props} />
  )
}

export function Th({ className, numeric, ...props }: ComponentProps<'th'> & { numeric?: boolean }) {
  return (
    <th
      scope="col"
      className={cn(
        'border-b border-border bg-card px-4 py-2.5 text-left text-[13px] font-semibold whitespace-nowrap text-muted-foreground',
        numeric && 'text-right',
        className,
      )}
      {...props}
    />
  )
}

export function Td({ className, numeric, ...props }: ComponentProps<'td'> & { numeric?: boolean }) {
  return (
    <td
      className={cn(
        'border-b border-border px-4 py-3.5 align-middle [tr:last-child>&]:border-b-0',
        numeric && 'text-right tabular-nums',
        className,
      )}
      {...props}
    />
  )
}

export function Tr({
  className,
  selected,
  ...props
}: ComponentProps<'tr'> & { selected?: boolean }) {
  return (
    <tr
      aria-selected={selected}
      className={cn(selected && '[&>td]:bg-primary-soft', className)}
      {...props}
    />
  )
}

/** The phone form of a table: one card per row, label and value pairs. */
export function CardList({ className, ...props }: ComponentProps<'ul'>) {
  return <ul className={cn('flex flex-col gap-2.5', className)} {...props} />
}

export function CardListItem({
  title,
  aside,
  fields,
  className,
}: {
  title: ReactNode
  aside?: ReactNode
  fields: readonly { label: ReactNode; value: ReactNode }[]
  className?: string
}) {
  return (
    <li
      className={cn('flex flex-col gap-3 rounded-xl border border-border bg-card p-4', className)}
    >
      <div className="flex items-center gap-3">
        <div className="min-w-0 flex-1 text-sm font-semibold">{title}</div>
        {aside}
      </div>
      <dl className="grid grid-cols-[minmax(96px,max-content)_minmax(0,1fr)] gap-x-4 gap-y-2.5 text-[14px] leading-[22px]">
        {fields.map((field, index) => (
          // Fields are positional within a row.
          <div key={index} className="contents">
            <dt className="text-muted-foreground">{field.label}</dt>
            <dd className="m-0 tabular-nums">{field.value}</dd>
          </div>
        ))}
      </dl>
    </li>
  )
}
