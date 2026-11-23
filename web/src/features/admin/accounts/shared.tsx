/**
 * Pieces both account pages use: the trust countdown, and the dialogs to turn
 * an account off and to remove it.
 */
import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { useTrust } from './trust'

import { useRemoveAccount, useUpdateAccount } from '@/api/accounts'
import { errorMessage } from '@/api/errors'
import type { AccountStatus } from '@/api/types'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { ConfirmDialog } from '@/components/ui/dialog'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { toast } from '@/components/ui/toast'
import { formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'

/** The countdown as the accounts table shows it: warning colour within a week, a dash when unknown. */
export function TrustText({
  status,
  trustExpiresAt,
  className,
}: {
  status: AccountStatus
  trustExpiresAt: string | null
  className?: string
}) {
  const { t } = useTranslation()
  const trust = useTrust(status, trustExpiresAt)
  if (trust.text === null) {
    return (
      <span className={className}>
        <span aria-hidden="true">—</span>
        <span className="sr-only">{t('Unknown')}</span>
      </span>
    )
  }
  return (
    <span className={cn('tabular-nums', trust.warn && 'font-semibold text-st-warn', className)}>
      {trust.text}
    </span>
  )
}

/** Asks before turning an account off: syncing stops and a run in progress is cancelled. */
export function TurnOffDialog({
  account,
  open,
  onOpenChange,
}: {
  account: { id: string; name: string; itemCount: number }
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const { t } = useTranslation()
  const update = useUpdateAccount(account.id)
  return (
    <ConfirmDialog
      open={open}
      onOpenChange={(next) => {
        if (!next) update.reset()
        onOpenChange(next)
      }}
      title={t('Turn off {name}?', { name: account.name })}
      description={t(
        'Syncing stops until an administrator turns it on again, and a sync in progress is cancelled. The {items} items already backed up stay in the vault and in the album.',
        { items: formatNumber(account.itemCount) },
      )}
      confirmLabel={t('Turn off')}
      tone="primary"
      pending={update.isPending}
      onConfirm={() =>
        update.mutate(
          { enabled: false },
          {
            onSuccess: () => {
              onOpenChange(false)
              toast({ title: t('{name} is turned off.', { name: account.name }) })
            },
          },
        )
      }
    >
      {update.isError ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, update.error)}</span>
        </Alert>
      ) : null}
    </ConfirmDialog>
  )
}

/**
 * Removing an account: what goes and what stays, and the account's name typed
 * again, since it cannot be undone.
 */
export function RemoveAccountDialog({
  account,
  backupPath,
  open,
  onOpenChange,
  onRemoved,
}: {
  account: { id: string; name: string; itemCount: number }
  /** Named in the text when known. */
  backupPath?: string
  open: boolean
  onOpenChange: (open: boolean) => void
  onRemoved?: () => void
}) {
  const { t } = useTranslation()
  const remove = useRemoveAccount(account.id)
  const [typed, setTyped] = useState('')
  const matches = typed.trim() === account.name.trim()
  const close = (next: boolean) => {
    if (!next) {
      setTyped('')
      remove.reset()
    }
    onOpenChange(next)
  }
  const points: ReactNode[] = [
    t('Syncing stops, and the account, its sync history and who can see it are removed.'),
    t('Its {items} items leave the album for everyone.', {
      items: formatNumber(account.itemCount),
    }),
    backupPath
      ? t('The files in {path} stay on the disk. Delete them there if you no longer want them.', {
          path: backupPath,
        })
      : t(
          'The files in its backup folder stay on the disk. Delete them there if you no longer want them.',
        ),
  ]
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={close}
      title={t('Remove {name}?', { name: account.name })}
      description={t('This cannot be undone. To back it up again, link it again.')}
      footer={
        <>
          <Button variant="ghost" onClick={() => close(false)}>
            {t('Cancel')}
          </Button>
          <Button
            variant="danger"
            disabled={!matches || remove.isPending}
            onClick={() =>
              remove.mutate(undefined, {
                onSuccess: () => {
                  close(false)
                  toast({ title: t('{name} was removed.', { name: account.name }) })
                  onRemoved?.()
                },
              })
            }
          >
            {t('Remove iCloud account')}
          </Button>
        </>
      }
    >
      <ul className="flex list-disc flex-col gap-1.5 pl-5 text-sm">
        {points.map((point, index) => (
          // Fixed, positional sentences.
          <li key={index}>{point}</li>
        ))}
      </ul>
      <Field label={t('Type the name, {name}, to confirm', { name: account.name })}>
        <Input
          value={typed}
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => setTyped(event.target.value)}
        />
      </Field>
      {remove.isError ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, remove.error)}</span>
        </Alert>
      ) : null}
    </ResponsiveDialog>
  )
}
