/**
 * The confirmation before removing items from the vault: they go to the
 * trash first, nothing changes in iCloud, and the note when some are kept
 * only in the vault. Opened from the selection bar, the viewer's "More
 * actions" and the review of what left iCloud.
 */
import { useTranslation } from 'react-i18next'

import { errorMessage } from '@/api/errors'
import { useRemoveFromVault } from '@/api/trash'
import type { AssetSummary, RemoveResult } from '@/api/types'
import { ConfirmDialog } from '@/components/ui/dialog'
import { toast } from '@/components/ui/toast'

export interface RemoveFromVaultDialogProps {
  items: readonly AssetSummary[]
  open: boolean
  onOpenChange: (open: boolean) => void
  /** Days the trash keeps items (the instance's policy). */
  trashDays?: number
  onRemoved?: (result: RemoveResult) => void
}

export function RemoveFromVaultDialog({
  items,
  open,
  onOpenChange,
  trashDays = 30,
  onRemoved,
}: RemoveFromVaultDialogProps) {
  const { t } = useTranslation()
  const remove = useRemoveFromVault()
  const count = items.length
  const vaultOnly = items.filter((item) => !item.inIcloud).length
  return (
    <ConfirmDialog
      open={open}
      onOpenChange={onOpenChange}
      tone="primary"
      title={t('Remove {count} items from the vault?', {
        count,
        defaultValue_one: 'Remove {count} item from the vault?',
      })}
      description={t(
        'They go to the trash first and can be restored for {days} days; only then are they deleted from the NAS.',
        { days: trashDays },
      )}
      confirmLabel={t('Move to the trash')}
      pending={remove.isPending}
      onConfirm={() => {
        remove.mutate(
          items.map((item) => item.id),
          {
            onSuccess: (result) => {
              onOpenChange(false)
              onRemoved?.(result)
            },
            onError: (error) => toast({ title: errorMessage(t, error) }),
          },
        )
      }}
    >
      <ul className="flex flex-col gap-2 text-sm">
        <li>
          {t(
            'Nothing changes in iCloud: photos still in iCloud stay there, and your iPhone still shows them.',
          )}
        </li>
        {vaultOnly > 0 ? (
          <li>
            {t(
              '{count} of them are only in the vault; once cleared from the trash, there is no other copy.',
              {
                count: vaultOnly,
                defaultValue_one:
                  '{count} of them is only in the vault; once cleared from the trash, there is no other copy.',
              },
            )}
          </li>
        ) : null}
        <li className="text-muted-foreground">{t('Recorded in the audit log')}</li>
      </ul>
    </ConfirmDialog>
  )
}
