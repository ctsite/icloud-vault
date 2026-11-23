import { AlertDialog as AlertPrimitive, Dialog as DialogPrimitive } from 'radix-ui'
import type { ComponentProps, ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from './button'
import { useFocusReturn } from './focus-return'

import { CloseIcon } from '@/components/icons/icons'
import { cn } from '@/lib/utils'

export const Dialog = DialogPrimitive.Root
export const DialogTrigger = DialogPrimitive.Trigger
export const DialogClose = DialogPrimitive.Close

export const overlayClass = 'fixed inset-0 z-50 bg-scrim'
export const dialogSurfaceClass = cn(
  'fixed top-1/2 left-1/2 z-50 flex max-h-[calc(100dvh-32px)] w-[calc(100%-32px)] max-w-[460px] -translate-x-1/2 -translate-y-1/2 flex-col',
  'overflow-y-auto rounded-2xl border border-border bg-popover text-popover-foreground shadow-e3 outline-none',
)

export interface DialogContentProps extends ComponentProps<typeof DialogPrimitive.Content> {
  /** Shows a close button in the corner (forms); confirmations rely on Cancel. */
  showClose?: boolean
}

/** Rounded 16, shadow 3; opens without an entrance animation. */
export function DialogContent({
  className,
  children,
  showClose = false,
  onOpenAutoFocus,
  onCloseAutoFocus,
  ...props
}: DialogContentProps) {
  const { t } = useTranslation()
  const returnFocus = useFocusReturn(onOpenAutoFocus, onCloseAutoFocus)
  return (
    <DialogPrimitive.Portal>
      <DialogPrimitive.Overlay className={overlayClass} />
      <DialogPrimitive.Content
        className={cn(dialogSurfaceClass, className)}
        {...returnFocus}
        {...props}
      >
        {children}
        {showClose ? (
          <DialogPrimitive.Close asChild>
            <Button
              variant="ghost"
              size="icon-sm"
              className="absolute top-3 right-3"
              aria-label={t('Close')}
            >
              <CloseIcon size={18} />
            </Button>
          </DialogPrimitive.Close>
        ) : null}
      </DialogPrimitive.Content>
    </DialogPrimitive.Portal>
  )
}

export function DialogHeader({ className, ...props }: ComponentProps<'div'>) {
  return <div className={cn('flex flex-col gap-1.5 px-[22px] pt-5 pb-2', className)} {...props} />
}

export function DialogBody({ className, ...props }: ComponentProps<'div'>) {
  return <div className={cn('flex flex-col gap-4 px-[22px] py-2', className)} {...props} />
}

export function DialogFooter({ className, ...props }: ComponentProps<'div'>) {
  return (
    <div
      className={cn('flex flex-wrap justify-end gap-2 px-[22px] pt-3.5 pb-[18px]', className)}
      {...props}
    />
  )
}

export function DialogTitle({ className, ...props }: ComponentProps<typeof DialogPrimitive.Title>) {
  return <DialogPrimitive.Title className={cn('text-lg', className)} {...props} />
}

export function DialogDescription({
  className,
  ...props
}: ComponentProps<typeof DialogPrimitive.Description>) {
  return (
    <DialogPrimitive.Description
      className={cn('text-sm text-muted-foreground', className)}
      {...props}
    />
  )
}

export interface ConfirmDialogProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  title: ReactNode
  /** Say exactly what will be affected. */
  description: ReactNode
  confirmLabel: ReactNode
  cancelLabel?: ReactNode
  /** Danger puts the action in the destructive colour, on the right. */
  tone?: 'danger' | 'primary'
  pending?: boolean
  onConfirm: () => void
  children?: ReactNode
}

/** A confirmation: what happens and to what, Cancel on the left, the action on the right. */
export function ConfirmDialog({
  open,
  onOpenChange,
  title,
  description,
  confirmLabel,
  cancelLabel,
  tone = 'danger',
  pending = false,
  onConfirm,
  children,
}: ConfirmDialogProps) {
  const { t } = useTranslation()
  const returnFocus = useFocusReturn()
  return (
    <AlertPrimitive.Root open={open} onOpenChange={onOpenChange}>
      <AlertPrimitive.Portal>
        <AlertPrimitive.Overlay className={overlayClass} />
        <AlertPrimitive.Content className={dialogSurfaceClass} {...returnFocus}>
          <div className="flex flex-col gap-1.5 px-[22px] pt-5 pb-2">
            <AlertPrimitive.Title className="text-lg">{title}</AlertPrimitive.Title>
            <AlertPrimitive.Description className="text-sm text-muted-foreground">
              {description}
            </AlertPrimitive.Description>
          </div>
          {children ? <div className="px-[22px] py-2">{children}</div> : null}
          <div className="flex flex-wrap justify-end gap-2 px-[22px] pt-3.5 pb-[18px]">
            <AlertPrimitive.Cancel asChild>
              <Button variant="ghost">{cancelLabel ?? t('Cancel')}</Button>
            </AlertPrimitive.Cancel>
            <Button
              variant={tone === 'danger' ? 'danger' : 'primary'}
              disabled={pending}
              onClick={onConfirm}
            >
              {confirmLabel}
            </Button>
          </div>
        </AlertPrimitive.Content>
      </AlertPrimitive.Portal>
    </AlertPrimitive.Root>
  )
}
