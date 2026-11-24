import { useCallback, useRef } from 'react'

/**
 * Where focus goes when a dialog closes. Radix returns it to the dialog's
 * trigger, but most dialogs here open from state (a menu item, a button
 * that does more than open): without a trigger Radix would leave focus on
 * the page's body. This puts it back on what had it when the dialog opened;
 * when that was a menu item (gone with its menu), on what opened the menu;
 * when that is gone too (a removed row), on the page's heading.
 */
let lastOutsideOverlay: HTMLElement | null = null

if (typeof document !== 'undefined') {
  document.addEventListener(
    'focusin',
    (event) => {
      const target = event.target
      if (
        target instanceof HTMLElement &&
        !target.closest('[role="menu"], [role="dialog"], [role="alertdialog"], [role="listbox"]')
      ) {
        lastOutsideOverlay = target
      }
    },
    true,
  )
}

function fallback(): HTMLElement | null {
  const heading = document.querySelector<HTMLElement>('#main h1')
  if (heading && !heading.hasAttribute('tabindex')) heading.setAttribute('tabindex', '-1')
  return heading
}

/**
 * For a dialog's content: remembers where focus was when it opened (Radix's
 * open auto-focus fires before focus moves inside) and returns it on close.
 */
export function useFocusReturn(
  onOpenAutoFocus?: (event: Event) => void,
  onCloseAutoFocus?: (event: Event) => void,
) {
  const before = useRef<HTMLElement | null>(null)
  const onOpen = useCallback(
    (event: Event) => {
      const active = document.activeElement
      before.current =
        active instanceof HTMLElement && active !== document.body
          ? active.closest('[role="menu"], [role="listbox"]')
            ? lastOutsideOverlay
            : active
          : lastOutsideOverlay
      onOpenAutoFocus?.(event)
    },
    [onOpenAutoFocus],
  )
  const onClose = useCallback(
    (event: Event) => {
      onCloseAutoFocus?.(event)
      if (event.defaultPrevented) return
      event.preventDefault()
      const target = before.current?.isConnected ? before.current : fallback()
      before.current = null
      // The close can finish late (after its animation, on a slow device):
      // when focus has moved on meanwhile (another dialog opened, the person
      // went elsewhere), it stays there.
      const active = document.activeElement
      const closing = event.currentTarget instanceof Node ? event.currentTarget : null
      if (
        active instanceof HTMLElement &&
        active !== document.body &&
        active.isConnected &&
        !(closing?.contains(active) ?? false)
      ) {
        return
      }
      target?.focus({ preventScroll: true })
    },
    [onCloseAutoFocus],
  )
  return { onOpenAutoFocus: onOpen, onCloseAutoFocus: onClose }
}
