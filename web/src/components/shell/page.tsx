import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useNavigate } from 'react-router'

import { NotificationBell } from './notification-center'
import { usePageTitle } from './page-title'

import { ChevronLeftIcon, SearchIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

/**
 * The desktop top bar of the album pages: search, page controls (the account
 * filter) and the notification bell.
 */
export function TopBar({ children }: { children?: ReactNode }) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  return (
    <header className="flex flex-wrap items-center gap-3 border-b border-border px-8 py-3.5">
      <form
        role="search"
        className="relative flex max-w-[520px] flex-[1_1_280px] items-center"
        onSubmit={(e) => {
          e.preventDefault()
          // Searching goes to the search page with the words.
          const field = e.currentTarget.elements.namedItem('q')
          const q = field instanceof HTMLInputElement ? field.value.trim() : ''
          void navigate(q ? `/search?${new URLSearchParams({ q }).toString()}` : '/search')
        }}
      >
        <label htmlFor="top-search" className="sr-only">
          {t('Search')}
        </label>
        <SearchIcon className="pointer-events-none absolute left-3 text-faint-foreground" />
        <input
          id="top-search"
          name="q"
          type="search"
          placeholder={t('Search photos, albums, places, cameras')}
          className="h-10 w-full min-w-0 rounded-lg border border-input bg-card pr-3 pl-[42px] text-[15px] text-foreground"
        />
      </form>
      <div className="ml-auto flex flex-wrap items-center gap-2">
        {children}
        <NotificationBell />
      </div>
    </header>
  )
}

export interface PageHeaderProps {
  title: string
  description?: ReactNode
  /** Actions next to the title (desktop) or in the header row (phone). */
  actions?: ReactNode
  /** Phone only: a back link above the title ("‹ Administration"). */
  back?: { to: string; label: string }
  /** The bell sits at the top right of every desktop page; phones show it on Me. */
  bell?: boolean
  className?: string
}

/** A page's title row. Sets the document title as well. */
export function PageHeader({
  title,
  description,
  actions,
  back,
  bell = true,
  className,
}: PageHeaderProps) {
  usePageTitle(title)
  const desktop = useIsDesktop()
  if (desktop) {
    return (
      <div className={cn('flex flex-wrap items-center gap-3', className)}>
        <div className="flex-[1_1_320px]">
          <h1 className="text-xl">{title}</h1>
          {description ? <p className="text-sm text-muted-foreground">{description}</p> : null}
        </div>
        {actions}
        {bell ? <NotificationBell /> : null}
      </div>
    )
  }
  return (
    <div className={cn('flex flex-col', className)}>
      {back ? (
        <div className="-mx-3 -mt-1.5 flex items-center pb-1">
          <Button variant="ghost" asChild className="h-11 gap-0.5 pr-3 pl-1.5">
            <Link to={back.to}>
              <ChevronLeftIcon size={24} />
              {back.label}
            </Link>
          </Button>
        </div>
      ) : null}
      <div className="flex items-center gap-1">
        <h1 className="flex-1 text-xl">{title}</h1>
        {actions}
        {bell ? <NotificationBell iconSize={24} /> : null}
      </div>
      {description ? <p className="mt-1 text-sm text-muted-foreground">{description}</p> : null}
    </div>
  )
}

/** Page padding: 32 px sides on desktop, 16 on phones. */
export function PageBody({
  children,
  className,
  width = 'wide',
}: {
  children: ReactNode
  className?: string
  /** Narrow pages (Me) keep a readable column. */
  width?: 'wide' | 'narrow'
}) {
  return (
    <div
      className={cn(
        'flex w-full flex-col gap-6 px-4 pt-3 pb-8 md:gap-7 md:px-8 md:pt-7 md:pb-14',
        width === 'narrow' && 'md:max-w-[760px]',
        className,
      )}
    >
      {children}
    </div>
  )
}
