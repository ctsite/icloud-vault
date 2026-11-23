import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { Badge } from '@/components/ui/badge'
import { cn } from '@/lib/utils'

/** A section's title and the sentence under it. */
export function SectionHeading({
  id,
  title,
  description,
}: {
  id?: string
  title: string
  description: ReactNode
}) {
  return (
    <div>
      <h2 id={id} className="text-lg max-md:sr-only">
        {title}
      </h2>
      <p className="text-sm text-muted-foreground">{description}</p>
    </div>
  )
}

/** Labels and values in two columns (`.kv` in the designs). */
export function KeyValues({
  rows,
  className,
}: {
  rows: readonly { label: ReactNode; value: ReactNode; className?: string }[]
  className?: string
}) {
  return (
    <dl
      className={cn(
        'm-0 grid grid-cols-[minmax(96px,max-content)_minmax(0,1fr)] gap-x-4 gap-y-2.5 text-[14px] leading-[22px]',
        className,
      )}
    >
      {rows.map((row, index) => (
        // Rows are positional.
        <div key={index} className="contents">
          <dt className="text-muted-foreground">{row.label}</dt>
          <dd className={cn('m-0 min-w-0 break-words', row.className)}>{row.value}</dd>
        </div>
      ))}
    </dl>
  )
}

/** "Changed" beside a label whose value differs from what is in effect. */
export function ChangedBadge() {
  const { t } = useTranslation()
  return <Badge className="h-5">{t('Changed')}</Badge>
}

/** A label with an optional badge, for <Field label>. */
export function LabelWithBadge({ label, changed }: { label: string; changed: boolean }) {
  return (
    <span className="flex items-center gap-2">
      {label}
      {changed ? <ChangedBadge /> : null}
    </span>
  )
}
