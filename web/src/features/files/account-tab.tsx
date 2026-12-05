/**
 * An iCloud account's "Files" tab: the backup of its iCloud Drive. Turned
 * off, the owner and administrators start the four steps that turn it on
 * (nothing is downloaded before the last one). Turned on: what the vault
 * holds, where it backs up (fixed once set), which top-level folders, the
 * advanced rules, who sees the files, and what happens when files are
 * deleted or changed in iCloud. Changes wait in a bar at the bottom until
 * applied. Viewers with files read it.
 */
import { useId, useMemo, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { EnableFlow } from './enable-flow'
import { FilesHeldNotice } from './held-notice'
import { FolderChoice, type FolderDraft } from './folder-choice'
import { sameFolders, selectionUpdate } from './settings'

import { useViewerChange } from '@/api/accounts'
import { errorMessage, fieldMessage, hasCode } from '@/api/errors'
import { useFilesEstimate, useFilesSettings, useUpdateFilesSettings } from '@/api/files'
import type { AccountDetail, FilesSelection, FilesSettings } from '@/api/types'
import { paths } from '@/app/paths'
import {
  ChevronRightIcon,
  FolderIcon,
  HistoryIcon,
  InfoCircleIcon,
  ShieldIcon,
  UsersIcon,
} from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Avatar, PersonAvatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { ConfirmDialog } from '@/components/ui/dialog'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { ErrorState, Skeleton } from '@/components/ui/states'
import { Switch } from '@/components/ui/switch'
import { toast } from '@/components/ui/toast'
import { CardSection } from '@/features/admin/accounts/parts'
import { formatBytes, formatNumber, formatWhen } from '@/lib/format'
import { cn } from '@/lib/utils'

const MB = 1_000_000

interface Draft {
  folders: FolderDraft
  exclude: string
  maxMb: string
  /** Viewers whose files access changes: user id → sees the files. */
  viewers: Record<string, boolean>
}

function draftOf(settings: FilesSettings): Draft {
  return {
    folders: { folders: settings.selection.folders, newFolders: settings.selection.newFolders },
    exclude: settings.selection.exclude.join(', '),
    maxMb:
      settings.selection.maxFileBytes === null
        ? ''
        : String(Math.round(settings.selection.maxFileBytes / MB)),
    viewers: {},
  }
}

function selectionOf(draft: Draft): FilesSelection {
  const mb = Number(draft.maxMb.trim())
  return {
    folders: draft.folders.folders,
    newFolders: draft.folders.newFolders,
    exclude: draft.exclude
      .split(',')
      .map((p) => p.trim())
      .filter(Boolean),
    maxFileBytes: draft.maxMb.trim() === '' || !Number.isFinite(mb) ? null : Math.round(mb * MB),
  }
}

function sameSelection(a: FilesSelection, b: FilesSelection): boolean {
  return JSON.stringify(a) === JSON.stringify(b)
}

/** A row of the "after deleted or changed" card. */
function Fact({ icon, title, children }: { icon: ReactNode; title: string; children: ReactNode }) {
  return (
    <li className="flex gap-3 border-b border-border py-3 last:border-b-0">
      <span className="grid size-9 shrink-0 place-items-center rounded-lg bg-muted">{icon}</span>
      <span className="flex min-w-0 flex-col gap-0.5">
        <span className="text-sm font-semibold">{title}</span>
        <span className="text-cap text-muted-foreground">{children}</span>
      </span>
    </li>
  )
}

export function FilesTab({ account }: { account: AccountDetail }) {
  const { t } = useTranslation()
  const settings = useFilesSettings(account.id)
  const [flow, setFlow] = useState(false)
  if (settings.isPending) {
    return <Skeleton className="h-64 max-w-[880px] rounded-xl" />
  }
  if (settings.isError) {
    return (
      <ErrorState
        as="h2"
        title={t("Couldn't load the files settings")}
        className="max-w-[880px]"
        action={
          <Button size="sm" onClick={() => void settings.refetch()}>
            {t('Try again')}
          </Button>
        }
      >
        {errorMessage(t, settings.error)}
      </ErrorState>
    )
  }
  const data = settings.data
  if (flow && !data.enabled) {
    return <EnableFlow account={account} settings={data} onCancel={() => setFlow(false)} />
  }
  if (!data.enabled)
    return <TurnedOff account={account} settings={data} onStart={() => setFlow(true)} />
  return <TurnedOn key={JSON.stringify(data.selection)} account={account} settings={data} />
}

/** Not on: turned on for the first time with the four steps, or again with a switch. */
function TurnedOff({
  account,
  settings,
  onStart,
}: {
  account: AccountDetail
  settings: FilesSettings
  onStart: () => void
}) {
  const { t } = useTranslation()
  const id = useId()
  const update = useUpdateFilesSettings(account.id)
  // Turned on before: it synced, or (older layout) its folder was set. The
  // account folder's files/ is named even before the first time.
  const before =
    settings.lastSyncAt !== null ||
    settings.figures.files > 0 ||
    (!settings.folderFixed && settings.folder !== null)
  return (
    <div className="flex max-w-[880px] flex-col gap-4">
      <section
        aria-labelledby={id}
        className="flex flex-wrap items-center gap-4 rounded-xl border border-border bg-card px-5 py-[18px]"
      >
        <span className="grid size-11 shrink-0 place-items-center rounded-xl bg-primary-soft text-primary-soft-foreground">
          <FolderIcon size={24} />
        </span>
        <div className="flex min-w-0 flex-[1_1_320px] flex-col gap-0.5">
          <h2 id={id} className="text-md">
            {t('Back up iCloud Drive files')}
          </h2>
          <p className="text-sm text-muted-foreground">
            {before
              ? t(
                  'Turned off: what the vault holds stays, browsable in Files; nothing more is read from iCloud Drive.',
                )
              : t(
                  'The files and folders of iCloud Drive are backed up to the vault, to browse, preview and download in Files. Syncing only reads iCloud; files deleted in iCloud stay in the vault.',
                )}
          </p>
        </div>
        {settings.canManage ? (
          before ? (
            <Button
              variant="primary"
              disabled={update.isPending}
              onClick={() =>
                // The answer may arrive after the account's update re-rendered
                // this tab: follow the request itself (errors show as before).
                update.mutateAsync({ enabled: true }).then(
                  () => toast({ title: t('The backup of files is on again.') }),
                  () => undefined,
                )
              }
            >
              {t('Turn it on again')}
            </Button>
          ) : (
            <Button variant="primary" onClick={onStart}>
              {t('Turn on the backup of files')}
            </Button>
          )
        ) : (
          <span className="text-sm text-muted-foreground">
            {t('The owner or an administrator turns it on.')}
          </span>
        )}
      </section>
      {update.isError ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, update.error)}</span>
        </Alert>
      ) : null}
    </div>
  )
}

/** On: the settings, changed through the bar at the bottom. */
function TurnedOn({ account, settings }: { account: AccountDetail; settings: FilesSettings }) {
  const { t, i18n } = useTranslation()
  const manage = settings.canManage
  const [draft, setDraft] = useState<Draft>(() => draftOf(settings))
  const [turningOff, setTurningOff] = useState(false)
  const update = useUpdateFilesSettings(account.id)
  const viewerChange = useViewerChange(account.id)
  const estimate = useFilesEstimate(account.id, manage)
  const ids = { where: useId(), folders: useId(), advanced: useId(), who: useId(), after: useId() }

  const selection = useMemo(() => selectionOf(draft), [draft])
  const selectionChanged = !sameSelection(selection, settings.selection)
  const viewerChanges = Object.entries(draft.viewers).filter(
    ([userId, files]) => account.fileViewers.includes(userId) !== files,
  )
  const changes: string[] = []
  if (!sameFolders(selection, settings.selection)) {
    changes.push(t('the folders to back up'))
  }
  if (selection.newFolders !== settings.selection.newFolders) {
    changes.push(t('new folders'))
  }
  if (JSON.stringify(selection.exclude) !== JSON.stringify(settings.selection.exclude)) {
    changes.push(t('the names left out'))
  }
  if (selection.maxFileBytes !== settings.selection.maxFileBytes) changes.push(t('the size limit'))
  for (const [userId, files] of viewerChanges) {
    const viewer = account.viewers.find((v) => v.id === userId)
    if (!viewer) continue
    changes.push(
      files
        ? t('let {name} see the files', { name: viewer.displayName })
        : t('stop {name} seeing the files', { name: viewer.displayName }),
    )
  }
  const pending = changes.length > 0
  const figures = settings.figures

  async function apply() {
    try {
      if (selectionChanged) {
        await update.mutateAsync({
          enabled: true,
          selection: selectionUpdate(selection, settings.selection),
        })
      }
      for (const [userId, files] of viewerChanges) {
        await viewerChange.mutateAsync({ userId, add: true, files })
      }
      setDraft((d) => ({ ...d, viewers: {} }))
      toast({ title: t('The files settings are saved.') })
    } catch {
      // The error shows above the bar.
    }
  }

  const excludeError = fieldMessage(t, update.error, 'selection.exclude')
  const maxError = fieldMessage(t, update.error, 'selection.maxFileBytes')

  return (
    <div className={cn('flex max-w-[880px] flex-col gap-5', pending && 'pb-24')}>
      {settings.held ? (
        <FilesHeldNotice accountId={account.id} held={settings.held} canManage={manage} />
      ) : null}
      <section className="flex flex-col rounded-xl border border-border bg-card">
        <div className="flex flex-wrap items-start gap-4 px-5 py-[18px]">
          <span className="grid size-11 shrink-0 place-items-center rounded-xl bg-primary-soft text-primary-soft-foreground">
            <FolderIcon size={24} />
          </span>
          <div className="flex min-w-0 flex-[1_1_320px] flex-col gap-0.5">
            <h2 className="text-md" id={`${ids.where}-on`}>
              {t('Back up iCloud Drive files')}
            </h2>
            <p className="text-sm text-muted-foreground">
              {t(
                'The files and folders of iCloud Drive are backed up to the vault, to browse, preview and download in Files. Syncing only reads iCloud; files deleted in iCloud stay in the vault.',
              )}
            </p>
          </div>
          <Switch
            aria-labelledby={`${ids.where}-on`}
            checked
            disabled={!manage}
            onCheckedChange={(on) => {
              if (!on) setTurningOff(true)
            }}
          />
        </div>
        <div className="flex flex-wrap items-center gap-3 border-t border-border px-5 py-3.5">
          <span className="w-[72px] text-sm text-muted-foreground">
            {t('Now', { context: 'files' })}
          </span>
          <div className="flex min-w-0 flex-[1_1_300px] flex-col">
            <span className="text-sm font-semibold tabular-nums">
              {settings.state === 'first_sync'
                ? t('First sync in progress')
                : t('{files}, {size}; synced {when}', {
                    files: t('{n} files', {
                      count: figures.files,
                      n: formatNumber(figures.files),
                      defaultValue_one: '{n} file',
                    }),
                    size: formatBytes(figures.bytes),
                    when: settings.lastSyncAt
                      ? formatWhen(settings.lastSyncAt, i18n.language)
                      : '—',
                  })}
            </span>
            {figures.onlyInVault > 0 ? (
              <span className="text-cap text-muted-foreground tabular-nums">
                {t('{n} of them only in the vault (deleted in iCloud)', {
                  n: formatNumber(figures.onlyInVault),
                })}
              </span>
            ) : null}
          </div>
          <Button variant="ghost" size="sm" asChild>
            <Link to={paths.drive(account.id)}>
              {t('Open Files')}
              <ChevronRightIcon size={16} />
            </Link>
          </Button>
        </div>
      </section>

      <CardSection id={ids.where} title={t('Where it backs up')}>
        <Field
          label={t('Files folder')}
          hint={
            settings.folderFixed
              ? t(
                  "Always the account folder's files/: it moves with the account folder and can't be changed on its own.",
                )
              : t(
                  "It can't be changed once set. Inside an allowed backup root, apart from the photos folders.",
                )
          }
        >
          <Input value={settings.folder ?? ''} readOnly className="mono" />
        </Field>
        <p className="text-sm text-muted-foreground">
          {t(
            'Stored as iCloud Drive arranges it, folder by folder; the photos’ layout template does not apply.',
          )}
        </p>
        <p className="mono rounded-lg bg-muted px-3 py-2 text-[13px] break-all">
          {`${settings.folder ?? ''}/Documents/Taxes/2024 income tax return.pdf`}
        </p>
        <p className="flex items-start gap-2 text-cap text-muted-foreground">
          <InfoCircleIcon size={16} className="mt-0.5 shrink-0" />
          {t(
            'The backup folder has no password of its own: whoever can open it on the NAS sees the files.',
          )}
        </p>
      </CardSection>

      <CardSection id={ids.folders} title={t('Which folders to back up')}>
        <FolderChoice
          estimate={estimate}
          value={draft.folders}
          onChange={(folders) => setDraft((d) => ({ ...d, folders }))}
          disabled={!manage}
        />
      </CardSection>

      <CardSection id={ids.advanced} title={t('Advanced: names left out and a size limit')}>
        <div className="grid gap-4 md:grid-cols-2">
          <Field
            label={t('Leave out items with these names')}
            hint={t('Separated by commas; * stands for any text.')}
            error={excludeError}
          >
            <Input
              value={draft.exclude}
              disabled={!manage}
              placeholder="node_modules, *.tmp, .DS_Store"
              onChange={(event) => setDraft((d) => ({ ...d, exclude: event.target.value }))}
            />
          </Field>
          <Field
            label={t('Skip files larger than (MB)')}
            hint={t('Empty: no limit.')}
            error={maxError}
          >
            <Input
              inputMode="numeric"
              value={draft.maxMb}
              disabled={!manage}
              placeholder={t('No limit')}
              onChange={(event) =>
                setDraft((d) => ({ ...d, maxMb: event.target.value.replace(/[^\d.]/g, '') }))
              }
            />
          </Field>
        </div>
      </CardSection>

      <CardSection id={ids.who} title={t('Who sees these files')}>
        <ul className="flex flex-col">
          <li className="flex min-h-14 flex-wrap items-center gap-3 border-b border-border py-2">
            <PersonAvatar person={account.owner} />
            <span className="flex min-w-0 flex-1 flex-col">
              <span className="text-sm font-semibold">
                {account.owner?.displayName ?? t('No owner')}
              </span>
              <span className="text-cap text-muted-foreground">{t('Owner')}</span>
            </span>
            <span className="text-sm text-muted-foreground">{t('Photos and files')}</span>
          </li>
          {account.viewers.map((viewer) => {
            const sees = draft.viewers[viewer.id] ?? account.fileViewers.includes(viewer.id)
            const switchId = `files-${viewer.id}`
            return (
              <li
                key={viewer.id}
                className="flex min-h-14 flex-wrap items-center gap-3 border-b border-border py-2 last:border-b-0"
              >
                <Avatar name={viewer.displayName} colorIndex={viewer.avatarColor} />
                <span className="flex min-w-0 flex-1 flex-col">
                  <span className="text-sm font-semibold">{viewer.displayName}</span>
                  <span className="text-cap text-muted-foreground">
                    {account.fileViewers.includes(viewer.id)
                      ? t('Viewer, sees the photos and files')
                      : t('Viewer, sees the photos now')}
                  </span>
                </span>
                <label htmlFor={switchId} className="text-sm">
                  {t('Sees the files too')}
                </label>
                <Switch
                  id={switchId}
                  checked={sees}
                  disabled={!manage}
                  onCheckedChange={(on) =>
                    setDraft((d) => ({ ...d, viewers: { ...d.viewers, [viewer.id]: on } }))
                  }
                />
              </li>
            )
          })}
        </ul>
        <p className="text-cap text-muted-foreground">
          {t(
            'Files are shared per iCloud account, like photos, but given apart: a viewer of the photos does not see the files unless given them. Administrators and the super administrator who are not the owner or a viewer see neither the files nor their names.',
          )}
        </p>
      </CardSection>

      <CardSection id={ids.after} title={t('After files are deleted or changed in iCloud')}>
        <ul className="flex flex-col">
          <Fact icon={<ShieldIcon size={18} />} title={t('Deleted: they stay in the vault')}>
            {account.policy.mode === 'mirror'
              ? t(
                  'In mirror mode, what left iCloud goes to the trash {days} days later, as for photos.',
                  { days: formatNumber(account.policy.mirrorAfterDays) },
                )
              : t(
                  'As for photos: a file deleted in iCloud stays in its folder in the vault. Remove what you don’t want from “Recently deleted in iCloud” or with “Remove from the vault”; it waits in the trash for 30 days first.',
                )}
          </Fact>
          <Fact icon={<HistoryIcon size={18} />} title={t('Changed: the content before is kept')}>
            {t('When a file changes in iCloud, the vault keeps the content before for 30 days.')}
          </Fact>
          <Fact icon={<UsersIcon size={18} />} title={t('Folders shared with this account')}>
            {t('Folders other people share with this account are not backed up.')}
          </Fact>
        </ul>
      </CardSection>

      {update.isError || viewerChange.isError ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, update.error ?? viewerChange.error)}</span>
        </Alert>
      ) : null}

      {pending ? (
        <div
          role="region"
          aria-label={t('Changes not applied')}
          className="glass fixed inset-x-3 bottom-[max(16px,env(safe-area-inset-bottom))] z-30 mx-auto flex max-w-[880px] flex-wrap items-center gap-3 rounded-[22px] px-4 py-2.5 md:left-[calc(252px+32px)] md:right-8 md:mx-0"
        >
          <p className="min-w-0 flex-[1_1_240px] text-sm">
            {t('{n} changes not applied: {changes}', {
              count: changes.length,
              n: formatNumber(changes.length),
              changes: changes.reduce((before, after) => t('{before}; {after}', { before, after })),
              defaultValue_one: '{n} change not applied: {changes}',
            })}
          </p>
          <Button
            variant="ghost"
            onClick={() => {
              update.reset()
              viewerChange.reset()
              setDraft(draftOf(settings))
            }}
          >
            {t('Cancel changes')}
          </Button>
          <Button
            variant="primary"
            disabled={update.isPending || viewerChange.isPending}
            onClick={() => void apply()}
          >
            {t('Apply')}
          </Button>
        </div>
      ) : null}

      <ConfirmDialog
        open={turningOff}
        onOpenChange={setTurningOff}
        title={t('Turn off the backup of files?')}
        description={t(
          'Nothing more is read from iCloud Drive. What the vault holds stays, browsable in Files, and the trash is still cleared on time.',
        )}
        confirmLabel={t('Turn off the backup')}
        pending={update.isPending}
        onConfirm={() =>
          update.mutate(
            { enabled: false },
            {
              onSuccess: () => {
                setTurningOff(false)
                toast({ title: t('The backup of files is off.') })
              },
            },
          )
        }
      >
        {update.isError && hasCode(update.error, 'auth.forbidden') ? (
          <p role="alert" className="text-sm text-st-err">
            {errorMessage(t, update.error)}
          </p>
        ) : null}
      </ConfirmDialog>
    </div>
  )
}
