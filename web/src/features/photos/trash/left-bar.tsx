/**
 * The action bar of the review of what left iCloud while photos are
 * chosen: how many, that removed photos wait in the trash first, cancel,
 * and remove from the vault (through the removal dialog). Removing needs
 * the account's owner or the super administrator; otherwise the action is
 * disabled with the reason.
 */
import { useId, useState } from 'react'
import { Trans, useTranslation } from 'react-i18next'

import { useAccounts, useCurrentUser } from '@/api/queries'
import { changeCheck, useTrashDays } from '@/api/trash'
import type { AssetSummary } from '@/api/types'
import { TrashIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { RemoveFromVaultDialog } from '@/features/library/remove-dialog'
import { formatNumber } from '@/lib/format'

import { Reason } from './parts'

const barText = {
  strong: <span className="font-semibold" />,
  muted: <span className="text-muted-foreground" />,
}

export function LeftBar({
  items,
  onCancel,
  onDone,
}: {
  items: readonly AssetSummary[]
  /** Leaves selection mode. */
  onCancel: () => void
  /** The photos went to the trash. */
  onDone: () => void
}) {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const accounts = useAccounts().data?.items
  const trashDays = useTrashDays()
  const [removing, setRemoving] = useState(false)
  const reasonId = useId()
  const check = changeCheck(items, accounts, user.role)
  const values = { n: formatNumber(items.length), days: formatNumber(trashDays) }
  return (
    <Card className="sticky top-0 z-10 flex flex-wrap items-center gap-x-3.5 gap-y-2.5 px-4 py-3 max-md:[&>button]:h-11">
      <p className="flex-auto text-sm tabular-nums" aria-live="polite">
        {items.length === 1 ? (
          <Trans
            i18nKey="<strong>{n} item selected</strong><muted>; removed items stay in the trash for {days} days first</muted>"
            values={values}
            components={barText}
          />
        ) : (
          <Trans
            i18nKey="<strong>{n} items selected</strong><muted>; removed items stay in the trash for {days} days first</muted>"
            values={values}
            components={barText}
          />
        )}
      </p>
      <Button variant="ghost" onClick={onCancel}>
        {t('Cancel')}
      </Button>
      <Button
        disabled={items.length === 0 || !check.allowed}
        aria-describedby={check.allowed ? undefined : reasonId}
        onClick={() => setRemoving(true)}
      >
        <TrashIcon />
        {t('Remove from the vault')}
      </Button>
      {check.allowed ? null : (
        <Reason id={reasonId}>
          {t(
            '{n} of the chosen photos belong to iCloud accounts you only view. Only the owner or the super administrator can remove them from the vault.',
            { count: check.refused, n: formatNumber(check.refused) },
          )}
        </Reason>
      )}
      <RemoveFromVaultDialog
        items={items}
        open={removing}
        onOpenChange={setRemoving}
        trashDays={trashDays}
        onRemoved={onDone}
      />
    </Card>
  )
}
