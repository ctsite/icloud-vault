import { useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { SectionHeading } from './parts'
import { spaceTone } from './sections'

import { errorMessage, fieldMessage } from '@/api/errors'
import { useRoots, useRootChange } from '@/api/system'
import type { BackupRoot } from '@/api/types'
import { FolderIcon, PlusIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { ConfirmDialog } from '@/components/ui/dialog'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { Progress } from '@/components/ui/progress'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { ErrorState, Skeleton } from '@/components/ui/states'
import { Pill } from '@/components/ui/status'
import { joinNames } from '@/i18n/labels'
import { formatBytes } from '@/lib/format'
import { paths } from '@/app/paths'

function RootRow({
  root,
  last,
  onRemove,
}: {
  root: BackupRoot
  last: boolean
  onRemove: () => void
}) {
  const { t, i18n } = useTranslation()
  const tone = spaceTone(root)
  const used =
    root.totalBytes > 0 ? ((root.totalBytes - root.freeBytes) / root.totalBytes) * 100 : 0
  return (
    <li className="flex flex-wrap items-start gap-x-4 gap-y-3 p-5 [&+&]:border-t [&+&]:border-border">
      <FolderIcon className="mt-0.5 shrink-0 text-muted-foreground" />
      <div className="flex min-w-0 flex-[1_1_260px] flex-col gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <p className="mono font-semibold break-all">{root.path}</p>
          {tone === 'warn' ? <Pill tone="warn">{t('Low on space')}</Pill> : null}
          {tone === 'err' ? <Pill tone="err">{t('Almost full')}</Pill> : null}
        </div>
        {root.totalBytes > 0 ? (
          <>
            <Progress
              value={used}
              tone={tone === 'ok' ? 'brand' : tone}
              className="max-w-[360px]"
              label={t('Space used on {path}', { path: root.path })}
            />
            <p className="text-cap text-muted-foreground tabular-nums">
              {t('{free} free of {total}', {
                free: formatBytes(root.freeBytes),
                total: formatBytes(root.totalBytes),
              })}
            </p>
          </>
        ) : (
          // The server could not read the disk (it reports 0 for both sizes).
          <p className="text-cap text-muted-foreground">
            {t("This disk's free space can't be read.")}
          </p>
        )}
        <p className="text-sm">
          {root.accounts.length > 0
            ? t('Used by {accounts}', {
                accounts: joinNames(
                  i18n.language,
                  root.accounts.map((a) => a.name),
                ),
              })
            : t('No iCloud account backs up here yet.')}
        </p>
      </div>
      <Button
        variant="ghost"
        size="sm"
        disabled={last}
        title={last ? t('At least one backup root must remain.') : undefined}
        aria-label={t('Remove {path}', { path: root.path })}
        onClick={onRemove}
      >
        {t('Remove')}
      </Button>
    </li>
  )
}

/** The folders under which iCloud accounts' backup folders may go. */
export function RootsSection() {
  const { t, i18n } = useTranslation()
  const roots = useRoots()
  const change = useRootChange()
  const [path, setPath] = useState('')
  const [removing, setRemoving] = useState<BackupRoot | null>(null)
  const items = roots.data?.items ?? []

  function add(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    change.mutate({ path: path.trim(), add: true }, { onSuccess: () => setPath('') })
  }

  const addError =
    change.isError && change.variables.add
      ? (fieldMessage(t, change.error, 'path') ?? errorMessage(t, change.error))
      : undefined
  const removeError = change.isError && !change.variables.add ? change.error : null

  return (
    <section aria-labelledby="sys-storage" className="flex flex-col gap-6">
      <SectionHeading
        id="sys-storage"
        title={t('Allowed backup roots')}
        description={t(
          "Folders mounted into the container where iCloud accounts' backup folders may go. Nothing is written anywhere else.",
        )}
      />
      {roots.isPending ? (
        <Skeleton className="h-56 rounded-xl" />
      ) : roots.isError ? (
        <ErrorState
          title={t("Couldn't load the backup roots")}
          action={
            <Button size="sm" onClick={() => void roots.refetch()}>
              {t('Try again')}
            </Button>
          }
        >
          {errorMessage(t, roots.error)}
        </ErrorState>
      ) : (
        <Card>
          <ul className="m-0 list-none p-0">
            {items.map((root) => (
              <RootRow
                key={root.path}
                root={root}
                last={items.length === 1}
                onRemove={() => {
                  change.reset()
                  setRemoving(root)
                }}
              />
            ))}
          </ul>
        </Card>
      )}
      {removeError ? (
        <Alert tone="err" role="alert">
          <p>{errorMessage(t, removeError)}</p>
        </Alert>
      ) : null}
      <form onSubmit={add} noValidate className="flex flex-col gap-3">
        <h3 className="text-md">{t('Add a folder')}</h3>
        <div className="flex flex-wrap items-start gap-3">
          <Field
            className="flex-[1_1_280px]"
            label={t('Folder in the container')}
            hideLabel
            hint={t('A folder mounted into the container, such as /backup.')}
            error={addError}
          >
            <Input
              className="mono"
              autoComplete="off"
              spellCheck={false}
              placeholder="/backup"
              value={path}
              onChange={(e) => {
                setPath(e.target.value)
                if (change.isError) change.reset()
              }}
            />
          </Field>
          <Button
            type="submit"
            disabled={path.trim() === '' || change.isPending}
            className="max-md:h-12"
          >
            <PlusIcon />
            {t('Add', { context: 'root' })}
          </Button>
        </div>
      </form>
      {removing && removing.accounts.length > 0 ? (
        <ResponsiveDialog
          open
          onOpenChange={(open) => {
            if (!open) setRemoving(null)
          }}
          title={t("{path} can't be removed yet", { path: removing.path })}
          description={t(
            "{accounts} back up under it. Move their backup folders to another root first, on each account's page.",
            {
              accounts: joinNames(
                i18n.language,
                removing.accounts.map((a) => a.name),
              ),
              count: removing.accounts.length,
              defaultValue_one:
                "{accounts} backs up under it. Move its backup folder to another root first, on the account's page.",
            },
          )}
          footer={
            <Button variant="ghost" onClick={() => setRemoving(null)}>
              {t('Close')}
            </Button>
          }
        >
          <ul className="m-0 flex list-none flex-col gap-2 p-0">
            {removing.accounts.map((account) => (
              <li key={account.id} className="flex flex-col">
                <Link
                  to={paths.account(account.id)}
                  className="text-sm font-semibold text-primary underline-offset-[3px] hover:underline"
                >
                  {account.name}
                </Link>
                <span className="mono text-cap text-muted-foreground">{account.backupFolder}</span>
              </li>
            ))}
          </ul>
        </ResponsiveDialog>
      ) : null}
      <ConfirmDialog
        open={!!removing && removing.accounts.length === 0}
        onOpenChange={(open) => {
          if (!open) setRemoving(null)
        }}
        title={t('Remove {path} from the backup roots?', { path: removing?.path ?? '' })}
        description={t(
          'Files in it stay where they are; new backup folders can no longer be made there.',
        )}
        confirmLabel={t('Remove')}
        pending={change.isPending}
        onConfirm={() => {
          if (!removing) return
          change.mutate({ path: removing.path, add: false }, { onSettled: () => setRemoving(null) })
        }}
      />
    </section>
  )
}
