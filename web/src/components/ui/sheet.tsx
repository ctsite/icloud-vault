import { Dialog as DialogPrimitive } from 'radix-ui'
import type { ComponentProps } from 'react'

import { overlayClass } from './dialog'
import { useFocusReturn } from './focus-return'

import { cn } from '@/lib/utils'

export const Sheet = DialogPrimitive.Root
export const SheetTrigger = DialogPrimitive.Trigger
export const SheetClose = DialogPrimitive.Close
export const SheetTitle = DialogPrimitive.Title
export const SheetDescription = DialogPrimitive.Description

/** The phone's bottom sheet: thick glass, rounded 28 on the top edge only, with a grabber. */
export function SheetContent({
  className,
  children,
  onOpenAutoFocus,
  onCloseAutoFocus,
  ...props
}: ComponentProps<typeof DialogPrimitive.Content>) {
  const returnFocus = useFocusReturn(onOpenAutoFocus, onCloseAutoFocus)
  return (
    <DialogPrimitive.Portal>
      <DialogPrimitive.Overlay className={overlayClass} />
      <DialogPrimitive.Content
        className={cn(
          'fixed inset-x-0 bottom-0 z-50 flex max-h-[92dvh] flex-col overflow-y-auto rounded-t-[28px] border-b-0 glass-thick text-popover-foreground outline-none',
          'pb-[max(16px,env(safe-area-inset-bottom))]',
          className,
        )}
        {...returnFocus}
        {...props}
      >
        <div
          aria-hidden="true"
          className="mx-auto mt-2 h-[5px] w-9 shrink-0 rounded-full bg-input opacity-60"
        />
        {children}
      </DialogPrimitive.Content>
    </DialogPrimitive.Portal>
  )
}
