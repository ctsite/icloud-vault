/**
 * Pieces both account pages use: the trust countdown, and the dialogs to turn
 * an account off and to remove it.
 */
import { useId, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { useRemovalPreview, useRemoveAccount, useUpdateAccount } from '@/api/accounts'
import { errorMessage, fieldMessage } from '@/api/errors'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { RadioCard } from '@/components/ui/checkbox'
import { ConfirmDialog } from '@/components/ui/dialog'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { toast } from '@/components/ui/toast'
import { formatBytes, formatDay, formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'

/**
 * When the account last completed verification with a code from a trusted
 * device: only the fact (how long Apple trusts it is not known), or that it
 * never did here.
 */
export function LastVerified({ at, className }: { at: string | null; className?: string }) {
  const { t } = useTranslation()
  if (!at) {
    return (
      <span className={cn('text-muted-foreground', className)}>
        {t('Not verified with a code yet')}
      </span>
    )
  }
  return <span className={cn('tabular-nums', className)}>{formatDay(at)}</span>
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
 * Removing an account: what goes and what stays, whether the backed-up files
 * stay on the disk (the default) or go too, and the account's name typed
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
  const preview = useRemovalPreview(account.id, open)
  const [typed, setTyped] = useState('')
  const [files, setFiles] = useState<'keep' | 'erase'>('keep')
  const choice = useId()
  const matches = typed.trim() === account.name.trim()
  const close = (next: boolean) => {
    if (!next) {
      setTyped('')
      setFiles('keep')
      remove.reset()
    }
    onOpenChange(next)
  }
  // The account folder holds its photos, files and shared albums; the older layout, the photos folder.
  const path = preview.data ? (preview.data.accountFolder ?? preview.data.backupFolder) : backupPath
  const fileCount = preview.data?.files
  const points: ReactNode[] = [
    t('Syncing stops, and the account, its sync history and who can see it are removed.'),
    t('Its {items} items leave the album for everyone.', {
      items: formatNumber(account.itemCount),
    }),
  ]
  const confirmError = fieldMessage(t, remove.error, 'confirmName')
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
              remove.mutate(files === 'erase' ? { files, confirmName: typed } : { files }, {
                onSuccess: (result) => {
                  close(false)
                  toast({
                    title:
                      files === 'erase' && result
                        ? t('{name} was removed, and {n} files were deleted.', {
                            name: account.name,
                            count: result.filesErased,
                            n: formatNumber(result.filesErased),
                            defaultValue_one: '{name} was removed, and {n} file was deleted.',
                          })
                        : t('{name} was removed.', { name: account.name }),
                  })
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
      <fieldset className="flex flex-col gap-2">
        <legend className="mb-1.5 text-sm font-semibold">{t('The backed-up files')}</legend>
        <RadioCard
          name={choice}
          checked={files === 'keep'}
          onChange={() => setFiles('keep')}
          title={t('Keep them on the disk')}
          description={
            path
              ? t('The files in {path} stay. Delete them there if you no longer want them.', {
                  path,
                })
              : t(
                  'The files in its backup folder stay. Delete them there if you no longer want them.',
                )
          }
        />
        <RadioCard
          name={choice}
          checked={files === 'erase'}
          onChange={() => setFiles('erase')}
          title={t('Delete them too')}
          description={
            fileCount !== undefined && preview.data
              ? t(
                  'The {n} files this service wrote ({size}) are deleted. Anything else in the folder stays.',
                  {
                    count: fileCount,
                    n: formatNumber(fileCount),
                    size: formatBytes(preview.data.backupBytes),
                    defaultValue_one:
                      'The {n} file this service wrote ({size}) is deleted. Anything else in the folder stays.',
                  },
                )
              : t('The files this service wrote are deleted. Anything else in the folder stays.')
          }
        />
        {preview.data?.filesFolder ? (
          // The backup of iCloud Drive is kept or erased the same way.
          <p className="text-cap text-muted-foreground">
            {t(
              'The files folder of iCloud Drive, {path} ({n} files, {size}), is kept or deleted the same way.',
              {
                path: preview.data.filesFolder,
                n: formatNumber(preview.data.driveFiles),
                size: formatBytes(preview.data.driveBytes),
              },
            )}
          </p>
        ) : null}
      </fieldset>
      <Field
        label={t('Type the name, {name}, to confirm', { name: account.name })}
        error={confirmError}
      >
        <Input
          value={typed}
          autoComplete="off"
          spellCheck={false}
          onChange={(event) => setTyped(event.target.value)}
        />
      </Field>
      {remove.isError && !confirmError ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, remove.error)}</span>
        </Alert>
      ) : null}
    </ResponsiveDialog>
  )
}
