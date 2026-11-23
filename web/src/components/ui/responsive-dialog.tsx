import type { ReactNode } from 'react'

import {
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from './dialog'
import { Sheet, SheetContent, SheetDescription, SheetTitle } from './sheet'

import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

export interface ResponsiveDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  title: ReactNode
  description?: ReactNode
  children: ReactNode
  /** Buttons; on phones they sit at the bottom of the sheet, full width. */
  footer?: ReactNode
  className?: string
}

/** A dialog on larger screens, a bottom sheet on phones. */
export function ResponsiveDialog({
  open,
  onOpenChange,
  title,
  description,
  children,
  footer,
  className,
}: ResponsiveDialogProps) {
  const desktop = useIsDesktop()
  // Without a description, say so explicitly (Radix warns otherwise).
  const describedBy = description ? {} : { 'aria-describedby': undefined }
  if (desktop) {
    return (
      <Dialog open={open} onOpenChange={onOpenChange}>
        <DialogContent showClose className={cn('max-w-[480px]', className)} {...describedBy}>
          <DialogHeader className="pr-14">
            <DialogTitle>{title}</DialogTitle>
            {description ? <DialogDescription>{description}</DialogDescription> : null}
          </DialogHeader>
          <DialogBody>{children}</DialogBody>
          {footer ? <DialogFooter>{footer}</DialogFooter> : <div className="h-4" />}
        </DialogContent>
      </Dialog>
    )
  }
  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SheetContent className={className} {...describedBy}>
        <div className="flex flex-col gap-1.5 px-5 pt-4 pb-2">
          <SheetTitle className="text-lg">{title}</SheetTitle>
          {description ? (
            <SheetDescription className="text-sm text-muted-foreground">
              {description}
            </SheetDescription>
          ) : null}
        </div>
        <div className="flex flex-col gap-4 px-5 py-2">{children}</div>
        {footer ? (
          <div className="flex flex-col-reverse gap-2 px-5 pt-4 [&>*]:h-12 [&>*]:w-full [&>*]:rounded-[10px] [&>*]:text-[16px]">
            {footer}
          </div>
        ) : null}
      </SheetContent>
    </Sheet>
  )
}
