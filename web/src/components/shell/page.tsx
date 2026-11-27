import type { ReactNode } from 'react'
import { Link } from 'react-router'

import { usePageTitle } from './page-title'
import { useInSettings } from './settings-shell'

import { ChevronLeftIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

/**
 * The row of a photo page's own controls under the floating top bar (the
 * account filter, the grid size, Select). The search field and the bell are
 * in the top bar itself.
 */
export function TopBar({ children }: { children?: ReactNode }) {
  if (!children) return null
  return (
    <div className="flex flex-wrap items-center gap-2 px-5 pt-1 pb-2">
      <div className="ml-auto flex flex-wrap items-center gap-2">{children}</div>
    </div>
  )
}

export interface PageHeaderProps {
  title: string
  description?: ReactNode
  /** Actions next to the title (desktop) or in the header row (phone). */
  actions?: ReactNode
  /** Phone only: a back link above the title, to the level above inside a page. */
  back?: { to: string; label: string }
  className?: string
}

/** A page's title row. Sets the document title as well. */
export function PageHeader({ title, description, actions, back, className }: PageHeaderProps) {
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
  /** In the settings space, status pages are at most 1060 wide and forms (`narrow`) 880, from the left; photo pages use the whole width. */
  width?: 'wide' | 'narrow'
}) {
  const settings = useInSettings()
  return (
    <div
      className={cn(
        'flex w-full flex-col gap-6 px-4 pt-1 pb-8 md:gap-7 md:px-8 md:pt-2 md:pb-14',
        !settings && 'md:px-5',
        settings && (width === 'narrow' ? 'md:max-w-[880px]' : 'md:max-w-[1060px]'),
        className,
      )}
    >
      {children}
    </div>
  )
}
