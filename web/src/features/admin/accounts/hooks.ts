/** Hooks for the account pages' words that depend on more than one value. */
import { useCallback, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { formatComing } from './format'

import type { AccountDetail } from '@/api/types'

/** When the next run is, or why there is none. */
export function useNextRunText(account: AccountDetail): string {
  const { t } = useTranslation()
  if (account.status === 'disabled') return t('Not scheduled')
  if (account.status === 'needs_reauth') return t('After signing in again')
  if (account.status === 'error') return t('Paused after repeated failures')
  if (account.schedule.enabled && account.nextRunAt) return formatComing(account.nextRunAt)
  if (account.sync) return t('After this sync')
  return t('Not scheduled')
}

/** The mirror mode's line: "Mirror, deleted here 7 days after iCloud". */
export function useMirrorText(days: number): string {
  const { t } = useTranslation()
  return days === 0
    ? t('Mirror, deleted here as soon as in iCloud')
    : t('Mirror, deleted here {count} days after iCloud', {
        count: days,
        defaultValue_one: 'Mirror, deleted here {count} day after iCloud',
      })
}

/**
 * Dialogs opened without a trigger element (from a menu, or by the page) put
 * focus back where it was when they opened; if that element is gone (a row
 * that was removed), on the page's heading.
 */
export function useReturnFocus() {
  const target = useRef<HTMLElement | null>(null)
  const remember = useCallback((element?: HTMLElement | null) => {
    const active = document.activeElement
    target.current = element ?? (active instanceof HTMLElement ? active : null)
  }, [])
  const restore = useCallback(() => {
    const element = target.current
    target.current = null
    requestAnimationFrame(() => {
      if (element?.isConnected) {
        element.focus()
        return
      }
      const heading = document.querySelector<HTMLElement>('#main h1')
      if (!heading) return
      if (!heading.hasAttribute('tabindex')) heading.setAttribute('tabindex', '-1')
      heading.focus()
    })
  }, [])
  return { remember, restore }
}

/**
 * Which of a page's dialogs is open. Each opening mounts it afresh (`key`
 * with `opening`), and closing returns focus to what opened it.
 */
export function useDialogs<T extends string>() {
  const [dialog, setDialog] = useState<T | null>(null)
  const [opening, setOpening] = useState(0)
  const { remember, restore } = useReturnFocus()
  const open = useCallback(
    (name: T, from?: HTMLElement | null) => {
      remember(from)
      setOpening((n) => n + 1)
      setDialog(name)
    },
    [remember],
  )
  const props = (name: T) => ({
    open: dialog === name,
    onOpenChange: (next: boolean) => {
      if (next) {
        setDialog(name)
        return
      }
      setDialog(null)
      restore()
    },
  })
  return { dialog, opening, open, props }
}
