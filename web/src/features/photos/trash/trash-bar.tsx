/**
 * The trash's action bar while items are chosen: how many, clear the
 * selection, clear them now (asks first, in the bar itself), restore them
 * (the primary action). Restoring and clearing need the account's owner or
 * the super administrator; otherwise both are disabled with the reason.
 */
import { useEffect, useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { errorMessage } from '@/api/errors'
import { useAccounts, useCurrentUser } from '@/api/queries'
import { changeCheck, usePurge, useRestore } from '@/api/trash'
import type { AssetSummary } from '@/api/types'
import { RetryIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { toast } from '@/components/ui/toast'
import { formatNumber } from '@/lib/format'

import { focusHeading } from './hooks'
import { Reason } from './parts'

export function TrashBar({
  items,
  onClear,
  onDone,
}: {
  items: readonly AssetSummary[]
  /** Chooses nothing, staying in selection mode. */
  onClear: () => void
  /** The items were restored or cleared: leave selection mode. */
  onDone: () => void
}) {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const accounts = useAccounts().data?.items
  const restore = useRestore()
  const purge = usePurge()
  // The question is about this choice: choosing anew closes it.
  const choice = items.map((item) => item.id).join(',')
  const [askedFor, setAskedFor] = useState<string | null>(null)
  const confirming = askedFor === choice
  const clearNow = useRef<HTMLButtonElement>(null)
  const cancel = useRef<HTMLButtonElement>(null)
  const panelRef = useRef<HTMLDivElement>(null)
  const titleId = useId()
  const bodyId = useId()
  const reasonId = useId()
  const count = items.length
  const n = formatNumber(count)
  const check = changeCheck(items, accounts, user.role)
  const blocked = count === 0 || !check.allowed
  const busy = restore.isPending || purge.isPending
  const error = restore.error ?? purge.error

  function closeConfirm() {
    setAskedFor(null)
    purge.reset()
    clearNow.current?.focus()
  }

  // The question takes focus on its safe answer; Escape closes it, as a dialog's would.
  useEffect(() => {
    if (!confirming) return undefined
    cancel.current?.focus()
    const panel = panelRef.current
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || !panel?.contains(document.activeElement)) return
      event.preventDefault()
      setAskedFor(null)
      clearNow.current?.focus()
    }
    document.addEventListener('keydown', onKey)
    return () => document.removeEventListener('keydown', onKey)
  }, [confirming])

  return (
    <Card className="sticky top-0 z-10 flex flex-col shadow-e2">
      <div className="flex flex-wrap items-center gap-x-3.5 gap-y-2.5 px-4 py-3 max-md:[&>button]:h-11">
        <p className="flex-auto text-md tabular-nums" aria-live="polite">
          {t('{n} items selected', { count, n, defaultValue_one: '{n} item selected' })}
        </p>
        <Button variant="ghost" onClick={onClear} disabled={count === 0 || busy}>
          {t('Clear selection')}
        </Button>
        <div className="flex gap-3.5 max-md:w-full max-md:gap-2 max-md:[&>button]:h-11 max-md:[&>button]:flex-1">
          <Button
            ref={clearNow}
            variant="danger-ghost"
            aria-expanded={confirming}
            aria-describedby={check.allowed ? undefined : reasonId}
            disabled={blocked || busy}
            onClick={() => {
              restore.reset()
              setAskedFor(choice)
            }}
          >
            {t('Clear now')}
          </Button>
          <Button
            variant="primary"
            aria-describedby={check.allowed ? undefined : reasonId}
            disabled={blocked || busy}
            onClick={() => {
              setAskedFor(null)
              restore.mutate(
                items.map((item) => item.id),
                {
                  onSuccess: (result) => {
                    toast({
                      title: t('Restored {n} items', {
                        count: result.restored,
                        n: formatNumber(result.restored),
                        defaultValue_one: 'Restored {n} item',
                      }),
                    })
                    onDone()
                    focusHeading()
                  },
                },
              )
            }}
          >
            <RetryIcon />
            {t('Restore')}
          </Button>
        </div>
        {check.allowed ? null : (
          <Reason id={reasonId}>
            {t(
              '{n} of the chosen items belong to iCloud accounts you only view. Only the owner or the super administrator can restore or clear them.',
              { count: check.refused, n: formatNumber(check.refused) },
            )}
          </Reason>
        )}
        {error && !confirming ? (
          <p role="alert" className="basis-full text-sm text-st-err">
            {errorMessage(t, error)}
          </p>
        ) : null}
      </div>
      {confirming ? (
        <div
          ref={panelRef}
          role="alertdialog"
          aria-labelledby={titleId}
          aria-describedby={bodyId}
          className="flex flex-wrap items-center gap-x-5 gap-y-3 rounded-b-xl border-t border-border bg-st-err-bg px-4 py-3.5"
        >
          <div className="min-w-0 flex-[1_1_420px]">
            <p id={titleId} className="font-semibold tabular-nums">
              {t('Clear these {n} items now?', {
                count,
                n,
                defaultValue_one: 'Clear this item now?',
              })}
            </p>
            <p id={bodyId} className="text-sm">
              {t(
                "Clearing deletes their files from the NAS, and they can't be restored. Photos in iCloud aren't affected.",
              )}
            </p>
            {purge.isError ? (
              <p role="alert" className="mt-1 text-sm text-st-err">
                {errorMessage(t, purge.error)}
              </p>
            ) : null}
          </div>
          <div className="flex gap-2 max-md:w-full max-md:[&>button]:h-11 max-md:[&>button]:flex-1">
            <Button ref={cancel} variant="ghost" onClick={closeConfirm}>
              {t('Cancel')}
            </Button>
            <Button
              variant="danger"
              disabled={busy}
              onClick={() =>
                purge.mutate(
                  items.map((item) => item.id),
                  {
                    onSuccess: (result) => {
                      setAskedFor(null)
                      toast({
                        title: t('Cleared {n} items', {
                          count: result.purged,
                          n: formatNumber(result.purged),
                          defaultValue_one: 'Cleared {n} item',
                        }),
                      })
                      onDone()
                      focusHeading()
                    },
                  },
                )
              }
            >
              {t('Clear {n} items', { count, n, defaultValue_one: 'Clear {n} item' })}
            </Button>
          </div>
        </div>
      ) : null}
    </Card>
  )
}
