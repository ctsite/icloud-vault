import { Toast as ToastPrimitive } from 'radix-ui'
import { useSyncExternalStore, type ReactNode } from 'react'

import { Button } from './button'

import { CheckIcon } from '@/components/icons/icons'

/**
 * Toasts report the result of an action: inverted colours, the result on the
 * left and at most one action on the right. Errors are never toasts; they stay
 * where they happened.
 */
export interface ToastOptions {
  title: ReactNode
  action?: { label: ReactNode; altText: string; onClick: () => void }
  /** Milliseconds; default 5 s. */
  duration?: number
}

interface ToastItem extends ToastOptions {
  id: number
}

let items: ToastItem[] = []
let nextId = 1
const listeners = new Set<() => void>()

function emit() {
  for (const listener of listeners) listener()
}

export function toast(options: ToastOptions): number {
  const id = nextId++
  items = [...items, { ...options, id }]
  emit()
  return id
}

function dismiss(id: number) {
  items = items.filter((item) => item.id !== id)
  emit()
}

function useToasts(): ToastItem[] {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener)
      return () => listeners.delete(listener)
    },
    () => items,
    () => items,
  )
}

export function Toaster({
  label,
  regionLabel,
}: {
  label: string
  /** The name of the region the toasts appear in, with the key that jumps there. */
  regionLabel: string
}) {
  const toasts = useToasts()
  return (
    <ToastPrimitive.Provider swipeDirection="down" label={label}>
      {toasts.map((item) => (
        <ToastPrimitive.Root
          key={item.id}
          duration={item.duration ?? 5000}
          onOpenChange={(open) => {
            if (!open) dismiss(item.id)
          }}
          className="flex items-center gap-3 rounded-xl bg-foreground py-3 pr-3.5 pl-4 text-[14px] leading-5 text-background shadow-e3"
        >
          <CheckIcon className="shrink-0" />
          <ToastPrimitive.Title className="min-w-0 flex-1">{item.title}</ToastPrimitive.Title>
          {item.action ? (
            <ToastPrimitive.Action altText={item.action.altText} asChild>
              <Button
                variant="ghost"
                size="sm"
                className="text-background hover:not-disabled:bg-background/12"
                onClick={item.action.onClick}
              >
                {item.action.label}
              </Button>
            </ToastPrimitive.Action>
          ) : null}
        </ToastPrimitive.Root>
      ))}
      <ToastPrimitive.Viewport
        label={regionLabel}
        className="fixed inset-x-4 bottom-[calc(96px+env(safe-area-inset-bottom))] z-[60] m-0 flex list-none flex-col items-center gap-2 p-0 outline-none md:bottom-6"
      />
    </ToastPrimitive.Provider>
  )
}
