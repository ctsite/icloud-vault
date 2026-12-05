/**
 * Turning on the backup of an account's files inside its Files tab: before
 * you start (what is backed up, that syncing only reads iCloud, that
 * Advanced Data Protection can't be backed up, who sees the files, where
 * they go), which top-level folders, and a last check with the estimate.
 * An account with an account folder keeps its files in its fixed `files/`
 * (three steps); one of the older layout first chooses the files folder
 * (four steps, "where" second). Nothing is downloaded before
 * "Start the first sync"; the first sync then runs in the background.
 */
import { useId, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { FolderChoice, type FolderDraft } from './folder-choice'

import { fieldMessage, errorMessage, hasCode, isApiError } from '@/api/errors'
import { useFilesEstimate, useUpdateFilesSettings } from '@/api/files'
import { useLinkContext } from '@/api/link'
import type { AccountDetail, FilesSettings } from '@/api/types'
import {
  AlertCircleIcon,
  ServerIcon,
  FolderIcon,
  InfoCircleIcon,
  LockIcon,
  ShieldIcon,
  SyncIcon,
  UsersIcon,
} from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { PersonAvatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { StepBar } from '@/components/ui/stepper'
import { toast } from '@/components/ui/toast'
import { formatBytes, formatList, formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'

type Step = 0 | 1 | 2 | 3

function Point({ icon, title, children }: { icon: ReactNode; title: string; children: ReactNode }) {
  return (
    <li className="flex gap-3.5 border-b border-border px-4 py-3.5 last:border-b-0">
      <span className="grid size-9 shrink-0 place-items-center rounded-lg bg-muted">{icon}</span>
      <span className="flex min-w-0 flex-col gap-0.5">
        <span className="text-sm font-semibold">{title}</span>
        <span className="text-sm text-muted-foreground">{children}</span>
      </span>
    </li>
  )
}

export function EnableFlow({
  account,
  settings,
  onCancel,
}: {
  account: AccountDetail
  settings: FilesSettings
  onCancel: () => void
}) {
  const { t, i18n } = useTranslation()
  const headingId = useId()
  const [step, setStep] = useState<Step>(0)
  const [folder, setFolder] = useState(settings.defaultFolder)
  const [folders, setFolders] = useState<FolderDraft>({ folders: null, newFolders: true })
  const estimate = useFilesEstimate(account.id, step >= 2)
  const update = useUpdateFilesSettings(account.id)
  const link = useLinkContext()
  const folderError = fieldMessage(t, update.error, 'folder')
  const viewers = account.viewers.filter((v) => !account.fileViewers.includes(v.id))
  const unavailable = estimate.isError && hasCode(estimate.error, 'files.unavailable')
  const root = link.data?.allowed
    ? link.data.roots.find((r) => folder.startsWith(`${r.path}/`))
    : undefined

  // The account folder's `files/` leaves nothing to choose: no "where" step.
  const fixed = settings.folderFixed
  const order: readonly Step[] = fixed ? [0, 2, 3] : [0, 1, 2, 3]
  const labels: Record<Step, string> = {
    0: t('Before you start'),
    1: t('Where it backs up'),
    2: t('Which folders'),
    3: t('Check', { context: 'step' }),
  }
  const steps = order.map((at) => ({ label: labels[at] }))
  const position = Math.max(0, order.indexOf(step))
  const move = (by: 1 | -1) => setStep(order[position + by] ?? step)

  function start() {
    // The account's update may replace this flow before the answer arrives,
    // and callbacks given to `mutate` do not run once it is gone: follow the
    // request itself, so the confirmation is never lost.
    update
      .mutateAsync({
        enabled: true,
        // Left out, the server uses the default: the account folder's `files/`.
        folder: fixed ? undefined : folder.trim(),
        selection: {
          folders: folders.folders,
          newFolders: folders.newFolders,
          exclude: [],
          maxFileBytes: null,
        },
        startSync: true,
      })
      .then(
        () => toast({ title: t('The backup of files is on; the first sync started.') }),
        (error: unknown) => {
          if (isApiError(error) && error.field('folder')) setStep(1)
        },
      )
  }

  const chosenNames = (estimate.data?.folders ?? [])
    .filter((f) => folders.folders === null || folders.folders.includes(f.key))
    .map((f) => f.name)
  const leftOut = (estimate.data?.folders ?? [])
    .filter((f) => folders.folders !== null && !folders.folders.includes(f.key))
    .map((f) => f.name)
  const chosenBytes = (estimate.data?.folders ?? [])
    .filter((f) => folders.folders === null || folders.folders.includes(f.key))
    .reduce((s, f) => s + (f.bytes ?? 0), estimate.data?.looseFiles.bytes ?? 0)
  const chosenItems = (estimate.data?.folders ?? [])
    .filter((f) => folders.folders === null || folders.folders.includes(f.key))
    .reduce((s, f) => s + (f.items ?? 0), estimate.data?.looseFiles.count ?? 0)

  let body: ReactNode
  if (step === 0) {
    body = (
      <ul className="m-0 flex list-none flex-col overflow-hidden rounded-xl border border-border bg-card p-0">
        <Point icon={<FolderIcon size={18} />} title={t('What is backed up')}>
          {t(
            'The files and folders of iCloud Drive, in the folders they are in; then browsed, previewed and downloaded in Files. Which folders, you choose in step {n}.',
            { n: formatNumber(order.indexOf(2) + 1) },
          )}
        </Point>
        <Point icon={<ShieldIcon size={18} />} title={t('Syncing only reads iCloud')}>
          {t(
            'The website never changes, moves or deletes anything in iCloud Drive. Once backed up, a file stays in the vault even when it is deleted in iCloud.',
          )}
        </Point>
        <Point
          icon={<LockIcon size={18} />}
          title={t('Accounts with Advanced Data Protection are not supported')}
        >
          {t(
            'With it, iCloud Drive is end-to-end encrypted and can’t be read on the web, so it can’t be backed up. The next steps check this account.',
          )}
        </Point>
        {fixed ? (
          <Point icon={<ServerIcon size={18} />} title={t("Stored in the account folder's files/")}>
            {t('In {path}, as iCloud Drive arranges it; there is no folder to choose.', {
              path: settings.defaultFolder,
            })}
          </Point>
        ) : null}
        <Point icon={<UsersIcon size={18} />} title={t('Who sees these files')}>
          {viewers.length > 0
            ? t(
                'The owner. {names} see the photos only and do not start seeing the files; give them the files afterwards if they should.',
                {
                  names: formatList(
                    viewers.map((v) => v.displayName),
                    i18n.language,
                  ),
                },
              )
            : t('The owner; viewers are given the files on their own.')}
        </Point>
      </ul>
    )
  } else if (step === 1) {
    body = (
      <div className="flex flex-col gap-4 rounded-xl border border-border bg-card px-5 py-[18px]">
        <Field
          label={t('Files folder')}
          hint={t(
            'Inside an allowed backup root, not overlapping the photos folder {photos} or another account’s folders. The default is beside the photos folder.',
            { photos: account.backupFolder.path },
          )}
          error={folderError}
        >
          <Input
            value={folder}
            className="mono"
            onChange={(event) => {
              setFolder(event.target.value)
              update.reset()
            }}
          />
        </Field>
        {root ? (
          <div className="flex flex-col overflow-hidden rounded-xl border border-border">
            <div className="flex items-center gap-2 bg-muted px-3.5 py-2 text-sm">
              <span className="mono flex-1 font-semibold">{root.path}</span>
              {root.totalBytes > 0 ? (
                <span className="text-cap text-muted-foreground tabular-nums">
                  {t('{size} free on this disk', { size: formatBytes(root.freeBytes) })}
                </span>
              ) : null}
            </div>
            <ul className="m-0 flex max-h-[240px] list-none flex-col overflow-y-auto p-0">
              {[
                ...new Set([
                  settings.defaultFolder.slice(root.path.length + 1),
                  ...root.folders.map((f) => f.name),
                ]),
              ].map((name) => {
                const entry = root.folders.find((f) => f.name === name)
                const path = `${root.path}/${name}`
                const chosen = folder.trim() === path
                return (
                  <li key={name} className="border-t border-border first:border-t-0">
                    <button
                      type="button"
                      disabled={entry?.inUse === true}
                      aria-pressed={chosen}
                      onClick={() => {
                        setFolder(path)
                        update.reset()
                      }}
                      className={cn(
                        'flex min-h-11 w-full items-center gap-3 px-3.5 py-2 text-left disabled:cursor-not-allowed',
                        chosen && 'bg-primary-soft/60',
                      )}
                    >
                      <FolderIcon size={18} className="shrink-0 text-muted-foreground" />
                      <span className="mono min-w-0 flex-1 truncate text-sm">{name}</span>
                      <span className="text-cap text-muted-foreground">
                        {entry?.inUse
                          ? t('In use')
                          : entry
                            ? t('Already there, empty')
                            : t('New folder, made at the first sync')}
                      </span>
                    </button>
                  </li>
                )
              })}
            </ul>
          </div>
        ) : null}
        <div className="flex flex-col gap-1.5">
          <span className="text-sm font-semibold">{t('How it is stored')}</span>
          <p className="text-sm text-muted-foreground">
            {t(
              'As iCloud Drive arranges it, folder by folder; the photos’ layout template does not apply.',
            )}
          </p>
          <p className="mono rounded-lg bg-muted px-3 py-2 text-[13px] break-all">
            {`${folder.trim()}/Documents/Taxes/2024 income tax return.pdf`}
          </p>
        </div>
        <p className="flex items-start gap-2 text-cap text-muted-foreground">
          <InfoCircleIcon size={16} className="mt-0.5 shrink-0" />
          {t(
            'The backup folder has no password of its own: whoever can open it on the NAS sees the files.',
          )}
        </p>
      </div>
    )
  } else if (step === 2) {
    body = (
      <div className="flex flex-col gap-3">
        {unavailable ? (
          <Alert tone="warn" role="alert" icon={<AlertCircleIcon />}>
            <span>
              {t(
                'iCloud Drive can’t be read on the web for this account: Advanced Data Protection is on. Turn it off on a device, then try again.',
              )}
            </span>
          </Alert>
        ) : (
          <FolderChoice estimate={estimate} value={folders} onChange={setFolders} />
        )}
        {estimate.data ? (
          <p className="text-cap text-muted-foreground tabular-nums">
            {t(
              'These are the top-level folders of iCloud Drive, as iCloud counted them just now; its sizes include its previews. All of it is about {size}.',
              { size: formatBytes(estimate.data.total.bytes ?? 0) },
            )}
          </p>
        ) : null}
      </div>
    )
  } else {
    body = (
      <div className="flex flex-col gap-4">
        <div className="flex flex-wrap gap-x-10 gap-y-3">
          <div>
            <p className="text-figure tabular-nums">{formatNumber(chosenItems)}</p>
            <p className="text-cap text-muted-foreground">{t('Files to back up, about')}</p>
          </div>
          <div>
            <p className="text-figure tabular-nums">{formatBytes(chosenBytes)}</p>
            <p className="text-cap text-muted-foreground">{t('Size, about')}</p>
          </div>
          {estimate.data?.freeBytes != null ? (
            <div>
              <p className="text-figure tabular-nums">{formatBytes(estimate.data.freeBytes)}</p>
              <p className="text-cap text-muted-foreground">{t('Free on the disk')}</p>
            </div>
          ) : null}
        </div>
        {estimate.data?.freeBytes != null && chosenBytes > estimate.data.freeBytes ? (
          <Alert tone="warn" icon={<AlertCircleIcon />}>
            <span>
              {t('The disk may not have room for all of it; the sync stops when it is full.')}
            </span>
          </Alert>
        ) : null}
        <dl className="m-0 grid grid-cols-[minmax(110px,max-content)_1fr_auto] items-stretch overflow-hidden rounded-xl border border-border bg-card text-sm">
          <dt className="border-b border-border px-4 py-3 text-muted-foreground">
            {t('iCloud account')}
          </dt>
          <dd className="col-span-2 m-0 flex items-center gap-2 border-b border-border px-4 py-3">
            <PersonAvatar size="sm" person={account.owner} />
            {account.name}
          </dd>
          <dt className="border-b border-border px-4 py-3 text-muted-foreground">
            {t('Files folder')}
          </dt>
          <dd className={cn('m-0 border-b border-border px-4 py-3', fixed && 'col-span-2')}>
            <span className="mono block break-all">
              {fixed ? settings.defaultFolder : folder.trim()}
            </span>
            <span className="text-cap text-muted-foreground">
              {fixed
                ? t("The account folder's fixed files/, as iCloud Drive arranges it")
                : t('Stored as iCloud Drive arranges it')}
            </span>
          </dd>
          {fixed ? null : (
            <dd className="m-0 flex items-center border-b border-border px-3 py-3">
              <Button variant="ghost" size="sm" onClick={() => setStep(1)}>
                {t('Change', { context: 'step' })}
              </Button>
            </dd>
          )}
          <dt className="border-b border-border px-4 py-3 text-muted-foreground">{t('Folders')}</dt>
          <dd className="m-0 border-b border-border px-4 py-3">
            <span className="block">
              {folders.folders === null
                ? t('Every top-level folder')
                : formatList(chosenNames, i18n.language) || t('None')}
            </span>
            <span className="text-cap text-muted-foreground">
              {[
                leftOut.length > 0
                  ? t('Not backed up: {names}', { names: formatList(leftOut, i18n.language) })
                  : null,
                folders.newFolders
                  ? t('Folders added later are backed up too')
                  : t('Folders added later are not backed up'),
              ]
                .filter((part): part is string => part !== null)
                .reduce<string>(
                  (before, after) => (before ? t('{before}; {after}', { before, after }) : after),
                  '',
                )}
            </span>
          </dd>
          <dd className="m-0 flex items-center border-b border-border px-3 py-3">
            <Button variant="ghost" size="sm" onClick={() => setStep(2)}>
              {t('Change', { context: 'step' })}
            </Button>
          </dd>
          <dt className="border-b border-border px-4 py-3 text-muted-foreground">
            {t('Who sees them')}
          </dt>
          <dd className="col-span-2 m-0 border-b border-border px-4 py-3">
            {viewers.length > 0
              ? t('The owner; {names} do not see the files', {
                  names: formatList(
                    viewers.map((v) => v.displayName),
                    i18n.language,
                  ),
                })
              : t('The owner')}
          </dd>
          <dt className="px-4 py-3 text-muted-foreground">{t('Deleted in iCloud')}</dt>
          <dd className="col-span-2 m-0 px-4 py-3">{t('They stay in the vault, as photos do')}</dd>
        </dl>
        <Alert tone="sync" icon={<SyncIcon />}>
          <span>
            <strong>{t('The first sync runs in the background.')}</strong>{' '}
            {t(
              'You can leave this page. Files appear in Files as they are downloaded, and the progress shows there and here; later syncs follow the account’s schedule.',
            )}
          </span>
        </Alert>
      </div>
    )
  }

  const canNext =
    step === 0 ||
    (step === 1 && folder.trim() !== '') ||
    (step === 2 &&
      !!estimate.data &&
      !unavailable &&
      (folders.folders === null || folders.folders.length > 0))

  return (
    <section aria-labelledby={headingId} className={cn('flex max-w-[880px] flex-col gap-5 pb-24')}>
      <div className="flex flex-wrap items-center gap-3">
        <span className="grid size-11 shrink-0 place-items-center rounded-xl bg-primary-soft text-primary-soft-foreground">
          <FolderIcon size={24} />
        </span>
        <div className="flex min-w-0 flex-1 flex-col">
          <h2 id={headingId} className="text-lg">
            {t('Turn on the backup of files')}
          </h2>
          <p className="text-sm text-muted-foreground">
            {t('{account}, {appleId}', { account: account.name, appleId: account.appleId })}
          </p>
        </div>
        <Button variant="ghost" onClick={onCancel}>
          {t('Cancel')}
        </Button>
      </div>
      <StepBar steps={steps} current={position} label={t('Steps')} minWidth={150} />
      <h3 className="text-md">{labels[step]}</h3>
      {body}
      {update.isError && !folderError ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, update.error)}</span>
        </Alert>
      ) : null}
      <div className="glass sticky bottom-[max(16px,env(safe-area-inset-bottom))] z-20 flex flex-wrap items-center gap-3 rounded-[22px] px-4 py-2.5 max-md:flex-nowrap max-md:p-1.5 max-md:[&>button]:h-12 max-md:[&>button]:flex-1">
        <p className="min-w-0 flex-[1_1_200px] text-sm text-muted-foreground max-md:hidden">
          {step === 0
            ? fixed
              ? t('Three steps. Nothing is downloaded before “Start the first sync” at the end.')
              : t('Four steps. Nothing is downloaded before “Start the first sync” at the end.')
            : t('Step {n} of {total}', {
                n: formatNumber(position + 1),
                total: formatNumber(order.length),
              })}
        </p>
        {step > 0 ? (
          <Button variant="ghost" onClick={() => move(-1)}>
            {t('Back', { context: 'step' })}
          </Button>
        ) : null}
        {step < 3 ? (
          <Button variant="primary" disabled={!canNext} onClick={() => move(1)}>
            {t('Next', { context: 'step' })}
          </Button>
        ) : (
          <Button variant="primary" disabled={update.isPending} onClick={start}>
            {t('Start the first sync')}
          </Button>
        )}
      </div>
    </section>
  )
}
