import type { ComponentProps, ReactNode } from 'react'
import { Link, type LinkProps } from 'react-router'

import { ChevronRightIcon } from '@/components/icons/icons'
import { cn } from '@/lib/utils'

export const rowClass =
  'flex min-h-14 items-center gap-3.5 bg-card px-4 py-2 text-left [&+&]:border-t [&+&]:border-border'

/** A settings row that leads to another page (phone lists, the Me page). */
export function RowLink({
  children,
  className,
  trailing,
  ...props
}: LinkProps & { trailing?: ReactNode }) {
  return (
    <Link className={cn(rowClass, 'hover:bg-muted', className)} {...props}>
      {children}
      {trailing}
      <ChevronRightIcon className="ml-auto text-faint-foreground" />
    </Link>
  )
}

/** The same row as a button (opens a dialog). */
export function RowButton({
  children,
  className,
  trailing,
  ...props
}: ComponentProps<'button'> & { trailing?: ReactNode }) {
  return (
    <button
      type="button"
      className={cn(rowClass, 'w-full border-0 hover:bg-muted', className)}
      {...props}
    >
      {children}
      {trailing}
      <ChevronRightIcon className="ml-auto text-faint-foreground" />
    </button>
  )
}

/** A plain row (no navigation): a label and a control. */
export function Row({ className, ...props }: ComponentProps<'div'>) {
  return <div className={cn(rowClass, className)} {...props} />
}
