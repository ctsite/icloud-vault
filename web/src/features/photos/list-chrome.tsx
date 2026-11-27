/**
 * What every list page of the album area puts around its grid: the top bar
 * (or, while choosing, the selection bar with removal and download, as on
 * the timeline) and the button that starts choosing.
 */
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { CheckCircleIcon } from '@/components/icons/icons'
import { AccountFilterMenu } from '@/components/shell/account-filter'
import { TopBar } from '@/components/shell/page'
import { Button } from '@/components/ui/button'
import type { GridSelection } from '@/features/library/grid/selection'
import { LibraryActions, SelectionBar } from '@/features/library/selection-bar'
import { useIsDesktop } from '@/lib/hooks'

/** The desktop top bar, or the selection bar while choosing (both sizes). */
export function ListTop({
  selection,
  children,
}: {
  selection?: GridSelection
  /** The top bar's controls (the account filter). */
  children?: ReactNode
}) {
  const desktop = useIsDesktop()
  if (selection?.active) {
    return <SelectionBar selection={selection} actions={<LibraryActions selection={selection} />} />
  }
  return desktop ? <TopBar>{children}</TopBar> : null
}

/** Starts choosing photos in the grid. */
export function SelectButton({
  selection,
  disabled,
  variant,
  className,
}: {
  selection: GridSelection
  disabled?: boolean
  variant?: 'secondary' | 'ghost' | 'glass-thin' | 'on-glass' | 'glass'
  className?: string
}) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  return (
    <Button
      variant={variant ?? (desktop ? 'secondary' : 'ghost')}
      className={className ?? (desktop ? undefined : 'h-11 px-2.5')}
      onClick={selection.start}
      disabled={disabled}
    >
      {desktop && variant !== 'glass-thin' && variant !== 'glass' ? <CheckCircleIcon /> : null}
      {t('Select')}
    </Button>
  )
}

/**
 * A list page around its grid, as the timeline: the header above the photos
 * (beside the date rail), the grid edge to edge on phones, and room for the
 * selection bar's actions while choosing.
 */
export function ListLayout({
  selection,
  filter = false,
  children,
}: {
  selection: GridSelection
  filter?: boolean
  /** Kept for the pages that say they have no date rail; the photos use the full width either way. */
  rail?: boolean
  children: ReactNode
}) {
  const desktop = useIsDesktop()
  return (
    <>
      <ListTop selection={selection}>{filter ? <AccountFilterMenu /> : null}</ListTop>
      <div
        className={desktop ? 'px-5 pt-2 pb-28' : selection.active ? 'pt-3 pb-[132px]' : 'pt-3 pb-4'}
      >
        {children}
      </div>
    </>
  )
}

/** The header above a grid: padded on phones, where the grid runs edge to edge. */
export function GridTop({ children }: { children: ReactNode }) {
  return <div className="flex flex-col gap-4 pb-6 max-md:px-4 max-md:pb-3">{children}</div>
}
