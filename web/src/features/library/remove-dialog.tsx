/**
 * The confirmation before removing items from the vault (no danger colour:
 * nothing is lost yet). They go to the trash first and can be restored for
 * the trash period, only then are they deleted from the NAS; nothing changes
 * in iCloud; when some are kept only in the vault, it says so. Opened from
 * the selection bar, the viewer's "More actions" and the review of what
 * left iCloud. On success it reports the result in a toast that can undo
 * it, then calls `onRemoved` (to leave the viewer, clear the selection).
 */
import { useQueryClient } from '@tanstack/react-query'
import { AlertDialog as AlertPrimitive } from 'radix-ui'
import { useTranslation } from 'react-i18next'

import { accountKeys } from '@/api/accounts'
import { errorMessage } from '@/api/errors'
import { libraryKeys } from '@/api/library'
import { queryKeys } from '@/api/queries'
import { trashApi, useRemoveFromVault, useTrashDays } from '@/api/trash'
import type { AssetSummary, RemoveResult } from '@/api/types'
import { CheckIcon, TrashIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { dialogSurfaceClass, overlayClass } from '@/components/ui/dialog'
import { useFocusReturn } from '@/components/ui/focus-return'
import { toast } from '@/components/ui/toast'
import { formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'

export interface RemoveFromVaultDialogProps {
  items: readonly AssetSummary[]
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Days the trash keeps items; the instance's policy (`GET /vault/summary`) when left out. */
  trashDays?: number
  onRemoved?: (result: RemoveResult) => void
}

export function RemoveFromVaultDialog({
  items,
  open,
  onOpenChange,
  trashDays,
  onRemoved,
}: RemoveFromVaultDialogProps) {
  const { t } = useTranslation()
  const client = useQueryClient()
  const remove = useRemoveFromVault()
  const policyDays = useTrashDays()
  const returnFocus = useFocusReturn()
  const days = formatNumber(trashDays ?? policyDays)
  const count = items.length
  const vaultOnly = items.filter((item) => !item.inIcloud).length

  function confirm() {
    const ids = items.map((item) => item.id)
    remove.mutate(ids, {
      onSuccess: (result) => {
        onOpenChange(false)
        toast({
          title: t('Moved {n} items to the trash', {
            count: result.removed,
            n: formatNumber(result.removed),
            defaultValue_one: 'Moved {n} item to the trash',
          }),
          action: {
            label: t('Undo'),
            altText: t('Restore them from the trash'),
            onClick: () => {
              void trashApi.restore(ids).then(() => {
                void client.invalidateQueries({ queryKey: libraryKeys.all })
                void client.invalidateQueries({ queryKey: queryKeys.vault })
                void client.invalidateQueries({ queryKey: accountKeys.all })
              })
            },
          },
        })
        onRemoved?.(result)
      },
    })
  }

  return (
    <AlertPrimitive.Root
      open={open}
      onOpenChange={(next) => {
        if (!next) remove.reset()
        onOpenChange(next)
      }}
    >
      <AlertPrimitive.Portal>
        <AlertPrimitive.Overlay className={overlayClass} />
        <AlertPrimitive.Content
          className={cn(dialogSurfaceClass, 'max-w-[500px]')}
          {...returnFocus}
        >
          <div className="flex gap-4 px-6 pt-6 pb-2 max-md:px-5 max-md:pt-5">
            <span className="grid size-11 flex-none place-items-center rounded-xl bg-muted">
              <TrashIcon size={24} />
            </span>
            <div className="flex min-w-0 flex-col gap-2">
              <AlertPrimitive.Title className="text-lg tabular-nums">
                {t('Remove {n} items from the vault?', {
                  count,
                  n: formatNumber(count),
                  defaultValue_one: 'Remove {n} item from the vault?',
                })}
              </AlertPrimitive.Title>
              <AlertPrimitive.Description className="text-sm">
                {t(
                  'They go to the trash first and can be restored for {days} days; only then are they deleted from the NAS.',
                  {
                    days,
                    count,
                    defaultValue_one:
                      'It goes to the trash first and can be restored for {days} days; only then is it deleted from the NAS.',
                  },
                )}
              </AlertPrimitive.Description>
            </div>
          </div>
          <ul className="flex flex-col gap-2.5 pt-3 pr-6 pb-[18px] pl-[84px] text-sm max-md:pr-5 max-md:pl-5">
            <li className="flex gap-2.5">
              <CheckIcon size={18} className="mt-0.5 shrink-0 text-muted-foreground" />
              <span>
                {t(
                  'Nothing changes in iCloud: photos still in iCloud stay there, and your iPhone still shows them.',
                )}
              </span>
            </li>
            {vaultOnly > 0 ? (
              <li className="flex gap-2.5">
                <CheckIcon size={18} className="mt-0.5 shrink-0 text-muted-foreground" />
                <span className="tabular-nums">
                  {t(
                    '{n} of them are only in the vault; once cleared from the trash, there is no other copy.',
                    {
                      count: vaultOnly,
                      n: formatNumber(vaultOnly),
                      defaultValue_one:
                        '{n} of them is only in the vault; once cleared from the trash, there is no other copy.',
                    },
                  )}
                </span>
              </li>
            ) : null}
          </ul>
          {remove.isError ? (
            <Alert tone="err" role="alert" className="mx-6 mb-4 max-md:mx-5">
              <span>{errorMessage(t, remove.error)}</span>
            </Alert>
          ) : null}
          <div className="flex flex-wrap items-center gap-2.5 border-t border-border px-6 pt-3.5 pb-5 max-md:px-5 max-md:[&>button]:h-11 max-md:[&>button]:flex-1">
            <p className="flex-[1_1_200px] text-cap text-muted-foreground">
              {t('Recorded in the audit log')}
            </p>
            <AlertPrimitive.Cancel asChild>
              <Button variant="ghost">{t('Cancel')}</Button>
            </AlertPrimitive.Cancel>
            <Button variant="primary" disabled={remove.isPending || count === 0} onClick={confirm}>
              {t('Move to the trash')}
            </Button>
          </div>
        </AlertPrimitive.Content>
      </AlertPrimitive.Portal>
    </AlertPrimitive.Root>
  )
}
