import type { ReactNode } from 'react'

import { cn } from '@/lib/utils'

/** A card with a heading and an optional action on its right (Change, Add viewer). */
export function CardSection({
  id,
  title,
  action,
  children,
  className,
}: {
  id: string
  title: ReactNode
  action?: ReactNode
  children: ReactNode
  className?: string
}) {
  return (
    <section
      aria-labelledby={id}
      className={cn(
        'flex min-w-0 flex-col gap-3 rounded-xl border border-border bg-card px-5 py-[18px]',
        className,
      )}
    >
      <div className="flex min-h-8 flex-wrap items-center gap-x-2 gap-y-1">
        <h2 id={id} className="flex-1 text-md whitespace-nowrap">
          {title}
        </h2>
        {action}
      </div>
      {children}
    </section>
  )
}

export interface KvItem {
  label: ReactNode
  value: ReactNode
  /** Machine strings (paths, templates): monospaced, broken anywhere. */
  mono?: boolean
}

/** Label and value pairs. */
export function Kv({
  items,
  className,
}: {
  items: readonly (KvItem | null)[]
  className?: string
}) {
  return (
    <dl
      className={cn(
        'grid grid-cols-[minmax(96px,max-content)_minmax(0,1fr)] gap-x-4 gap-y-2.5 text-[14px] leading-[22px]',
        className,
      )}
    >
      {items
        .filter((item): item is KvItem => item !== null)
        .map((item, index) => (
          // Positional pairs.
          <div key={index} className="contents">
            <dt className="text-muted-foreground">{item.label}</dt>
            <dd className={cn('m-0 min-w-0 tabular-nums', item.mono && 'mono break-all')}>
              {item.value}
            </dd>
          </div>
        ))}
    </dl>
  )
}
