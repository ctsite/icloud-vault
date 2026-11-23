/**
 * Pieces the trash and the review of what left iCloud share: the
 * breadcrumb, the page's header, the heading of a day, the empty state,
 * and the note while the list shows one iCloud account.
 */
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { ChevronRightIcon } from '@/components/icons/icons'
import { PageHeader } from '@/components/shell/page'
import { Button } from '@/components/ui/button'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

/** Albums › the page (desktop); phones get a back link to Me, where these pages live there. */
export function PageIntro({
  title,
  description,
  actions,
}: {
  title: string
  description: ReactNode
  /** Buttons beside the title (desktop) or under the description (phone). */
  actions?: ReactNode
}) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  return (
    <>
      {desktop ? (
        <nav
          aria-label={t('Breadcrumb')}
          className="flex items-center gap-1.5 text-sm text-muted-foreground"
        >
          <Link to="/albums" className="text-primary underline underline-offset-[3px]">
            {t('Albums')}
          </Link>
          <ChevronRightIcon size={16} />
          <span aria-current="page">{title}</span>
        </nav>
      ) : null}
      <PageHeader
        title={title}
        description={description}
        actions={desktop ? actions : undefined}
        back={desktop ? undefined : { to: '/me', label: t('Me') }}
        className="md:items-end md:gap-x-6"
      />
      {!desktop && actions ? (
        <div className="-mt-2 flex flex-wrap gap-2 [&>*]:h-11">{actions}</div>
      ) : null}
    </>
  )
}

/** The heading of a day: what happened that day, a line under it, and the count at the end. */
export function DayHeading({
  title,
  line,
  count,
  extra,
}: {
  title: string
  line: string
  count?: string
  /** Read to screen readers only (days left, shown on each photo). */
  extra?: string
}) {
  return (
    <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1.5 pb-3">
      <h2 className="text-md">{title}</h2>
      <span className="text-sm text-muted-foreground">{line}</span>
      {extra ? <span className="sr-only">{extra}</span> : null}
      {count ? (
        <span className="ml-auto text-cap text-faint-foreground tabular-nums">{count}</span>
      ) : null}
    </div>
  )
}

/** A page with nothing in it: a large icon, one sentence, how things get here, one way on. */
export function EmptyBox({
  icon,
  title,
  children,
}: {
  icon: ReactNode
  title: string
  children: ReactNode
}) {
  const { t } = useTranslation()
  return (
    <div className="flex flex-col items-center gap-3 rounded-2xl border border-dashed border-input px-4 py-24 text-center max-md:py-16">
      <span className="grid size-16 place-items-center rounded-[18px] bg-muted [&>svg]:size-7">
        {icon}
      </span>
      <h2 className="text-lg">{title}</h2>
      <p className="max-w-[440px] text-sm text-muted-foreground">{children}</p>
      <Button asChild className="max-md:h-11">
        <Link to="/albums">{t('Back to albums')}</Link>
      </Button>
    </div>
  )
}

/** While the list shows one iCloud account (`?account=`): which, and a way back to all of them. */
export function FilterNote({ name, onClear }: { name: string; onClear: () => void }) {
  const { t } = useTranslation()
  return (
    <p className="flex flex-wrap items-center gap-x-2 text-sm">
      <span>{t('Showing {account} only.', { account: name })}</span>
      <button
        type="button"
        className="font-medium text-primary underline underline-offset-[3px] max-md:min-h-11"
        onClick={onClear}
      >
        {t('Show all iCloud accounts')}
      </button>
    </p>
  )
}

/** The reason under a disabled action, linked to it with `aria-describedby`. */
export function Reason({
  id,
  children,
  className,
}: {
  id: string
  children: ReactNode
  className?: string
}) {
  return (
    <p id={id} className={cn('basis-full text-cap text-muted-foreground', className)}>
      {children}
    </p>
  )
}
