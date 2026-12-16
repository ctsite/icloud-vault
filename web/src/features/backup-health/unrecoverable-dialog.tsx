/**
 * The files of an account that can no longer be retrieved from iCloud: what
 * each is, where it goes back, how to restore it from the NAS's own backup,
 * and checking them again once they are back. A dialog on larger screens, a
 * bottom sheet on phones. An administrator who does not see the account's
 * photos gets the counts by kind only.
 */
import { Dialog as DialogPrimitive } from 'radix-ui'
import { useId, useState, type ReactNode } from 'react'
import { Trans, useTranslation } from 'react-i18next'

import { HealthIcon } from './parts'

import { useRecheck, useUnrecoverable } from '@/api/accounts'
import { errorMessage, isApiError } from '@/api/errors'
import type {
  HealthGroup,
  RecheckResult,
  UnrecoverableFile,
  UnrecoverableKind,
  UnrecoverableKindName,
  UnrecoverableList,
  UserSummary,
} from '@/api/types'
import {
  CopyIcon,
  EyeOffIcon,
  InfoCircleIcon,
  PhotoIcon,
  RetryIcon,
  SyncIcon,
} from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { DialogContent } from '@/components/ui/dialog'
import { SheetContent } from '@/components/ui/sheet'
import { toast } from '@/components/ui/toast'
import { copyText } from '@/lib/clipboard'
import { formatBytes, formatDate, formatDay, formatNumber, formatTime } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'
import { daysUntil } from '@/features/admin/accounts/format'

export interface UnrecoverableTarget {
  id: string
  name: string
  owner: UserSummary | null
  /** Administrators and the owner may check the files again; viewers may not. */
  canRecheck: boolean
}

function kindLabel(t: ReturnType<typeof useTranslation>['t'], kind: UnrecoverableKindName) {
  switch (kind) {
    case 'missing':
      return t('Missing', { context: 'file' })
    case 'size':
      return t('Wrong size')
    case 'hash':
      return t('Content differs')
  }
}

/** "1 photo, 1 video" */
function mediaLine(t: ReturnType<typeof useTranslation>['t'], kind: UnrecoverableKind): string {
  const photos = t('{n} photos', {
    context: 'kind',
    count: kind.photos,
    n: formatNumber(kind.photos),
    defaultValue_one: '{n} photo',
  })
  const videos = t('{n} videos', {
    count: kind.videos,
    n: formatNumber(kind.videos),
    defaultValue_one: '{n} video',
  })
  if (kind.photos > 0 && kind.videos > 0) return t('{photos}, {videos}', { photos, videos })
  if (kind.videos > 0) return videos
  return kind.photos > 0 ? photos : ''
}

/** "Found today 03:09", "Found Nov 21": the time only on the day itself. */
function found(t: ReturnType<typeof useTranslation>['t'], at: string, language: string): string {
  if (daysUntil(at) === 0) {
    return t('Found today at {time}', { time: formatTime(at, language) })
  }
  return t('Found {when}', { when: formatDay(at, language) })
}

function FileRow({ file, language }: { file: UnrecoverableFile; language: string }) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const meta = file.hidden
    ? t('Enter your password again to see hidden photos.')
    : file.takenAt && file.bytes !== null
      ? t('Taken {date}, {size}', {
          date: formatDate(file.takenAt, language),
          size: formatBytes(file.bytes, language),
        })
      : file.takenAt
        ? t('Taken {date}', { date: formatDate(file.takenAt, language) })
        : file.bytes !== null
          ? formatBytes(file.bytes, language)
          : null
  return (
    <li className="flex min-h-16 items-center gap-3 px-3.5 py-2 [&+&]:border-t [&+&]:border-border">
      <span className="grid size-12 shrink-0 place-items-center overflow-hidden rounded-lg bg-muted text-muted-foreground">
        {file.hidden ? (
          <EyeOffIcon size={20} />
        ) : file.thumbnail ? (
          <img src={file.thumbnail} alt="" className="size-full object-cover" loading="lazy" />
        ) : (
          <PhotoIcon size={20} />
        )}
      </span>
      <div className="flex min-w-0 flex-1 flex-col">
        <p className="flex flex-wrap items-center gap-x-2 gap-y-0.5">
          <span
            className={cn(
              'min-w-0 text-[13.5px] leading-5 font-semibold break-all',
              !file.hidden && 'mono',
            )}
          >
            {file.hidden ? t('Hidden item') : (file.fileName ?? t('No file name'))}
          </span>
          <Badge>{kindLabel(t, file.kind)}</Badge>
        </p>
        {meta ? <p className="text-cap text-muted-foreground tabular-nums">{meta}</p> : null}
        {desktop && file.path ? (
          <p className="mono text-cap break-all text-muted-foreground">{file.path}</p>
        ) : null}
        {desktop ? null : (
          <p className="text-cap text-muted-foreground tabular-nums">
            {found(t, file.foundAt, language)}
          </p>
        )}
      </div>
      {desktop ? (
        <span className="shrink-0 text-right text-cap text-muted-foreground tabular-nums">
          {found(t, file.foundAt, language)}
        </span>
      ) : null}
    </li>
  )
}

function KindRows({ kinds, language }: { kinds: UnrecoverableKind[]; language: string }) {
  const { t } = useTranslation()
  // The kinds found first, in the service's order; those with none last.
  const ordered = [...kinds].sort((a, b) => Number(a.count === 0) - Number(b.count === 0))
  return (
    <ul
      aria-label={t('By kind of problem')}
      className="m-0 flex list-none flex-col overflow-hidden rounded-[14px] border border-border bg-card p-0"
    >
      {ordered.map((kind) => (
        <li
          key={kind.kind}
          className={cn(
            'flex min-h-14 flex-wrap items-center gap-x-3 gap-y-0.5 px-3.5 py-2 [&+&]:border-t [&+&]:border-border',
            kind.count === 0 && 'text-muted-foreground',
          )}
        >
          <span className="w-24 shrink-0 font-semibold">{kindLabel(t, kind.kind)}</span>
          <span className="w-14 shrink-0 tabular-nums">
            {t('{n}', { context: 'files', count: kind.count, n: formatNumber(kind.count) })}
          </span>
          <span className="min-w-0 flex-1 text-sm text-muted-foreground">
            {kind.count > 0 ? mediaLine(t, kind) : null}
          </span>
          {kind.lastFoundAt && kind.count > 0 ? (
            <span className="shrink-0 text-cap text-muted-foreground tabular-nums">
              {found(t, kind.lastFoundAt, language)}
            </span>
          ) : null}
        </li>
      ))}
    </ul>
  )
}

function Steps({ folder, canRecheck }: { folder: string; canRecheck: boolean }) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const id = useId()
  const steps: ReactNode[] = desktop
    ? [
        t("Find these files in the NAS's own backup, such as a snapshot or a backup job."),
        <Trans
          key="put-back"
          i18nKey="Put them back where they were: in the account folder <mono>{path}</mono>, at the path shown on each row above."
          values={{ path: folder }}
          components={{ mono: <span className="mono break-all" /> }}
        />,
        canRecheck
          ? t('Press "Verify again". Files that are there and match leave this list.')
          : null,
      ]
    : [
        t("Find these files in the NAS's own backup."),
        t('Put them back where they were in the account folder.'),
        canRecheck ? t('Press "Verify again". Verified files leave the list.') : null,
      ]
  return (
    <section aria-labelledby={id} className="flex flex-col gap-2.5">
      <h3 id={id} className="text-sm font-semibold">
        {t('How to restore them')}
      </h3>
      <ol className="m-0 flex list-none flex-col gap-2 p-0 text-[14px] leading-[22px] max-md:text-[13.5px] max-md:leading-5">
        {steps
          .filter((step) => step !== null)
          .map((step, index) => (
            <li key={index} className="flex items-start gap-2.5">
              <span
                aria-hidden="true"
                className="inline-grid size-[22px] shrink-0 place-items-center rounded-full bg-muted text-[12.5px] leading-none font-semibold tabular-nums"
              >
                {index + 1}
              </span>
              <span className="min-w-0">{step}</span>
            </li>
          ))}
      </ol>
      {desktop ? (
        <p className="flex items-start gap-2 text-cap text-muted-foreground">
          <InfoCircleIcon size={16} className="mt-0.5" />
          <span>
            {t(
              'Without a backup to put back, these files cannot be recovered. They stay on this list until you remove the items from the vault.',
            )}
          </span>
        </p>
      ) : null}
    </section>
  )
}

/** What checking again found, in plain words. */
function resultLines(t: ReturnType<typeof useTranslation>['t'], result: RecheckResult): string[] {
  const n = (value: number) => ({ count: value, n: formatNumber(value) })
  const lines = [
    t('Verified {n} files again.', {
      ...n(result.checked),
      defaultValue_one: 'Verified {n} file again.',
    }),
  ]
  if (result.confirmed > 0) {
    lines.push(
      t('{n} are back and match.', {
        ...n(result.confirmed),
        defaultValue_one: '{n} is back and matches.',
      }),
    )
  }
  if (result.stillUnrecoverable > 0) {
    lines.push(
      t('{n} are still missing or damaged.', {
        ...n(result.stillUnrecoverable),
        defaultValue_one: '{n} is still missing or damaged.',
      }),
    )
  }
  if (result.requeued > 0) {
    lines.push(
      t('{n} are in iCloud again; the next sync downloads them.', {
        ...n(result.requeued),
        defaultValue_one: '{n} is in iCloud again; the next sync downloads it.',
      }),
    )
  }
  const unclear = result.unreadable + result.changed
  if (unclear > 0) {
    lines.push(
      t('{n} could not be read clearly and were left as they were.', {
        ...n(unclear),
        defaultValue_one: '{n} could not be read clearly and was left as it was.',
      }),
    )
  }
  if (result.remaining > 0) {
    lines.push(
      t('{n} are still to be verified.', {
        ...n(result.remaining),
        defaultValue_one: '{n} is still to be verified.',
      }),
    )
  }
  return lines
}

function recheckError(t: ReturnType<typeof useTranslation>['t'], error: unknown): string {
  if (isApiError(error) && error.code === 'sync.already_running') {
    return t('This account is syncing right now. Verify again once the sync has finished.')
  }
  if (isApiError(error) && error.code === 'account.folder_moving') {
    return t("This account's folders are moving. Verify again once they are in their new place.")
  }
  return errorMessage(t, error)
}

function useCopyPaths(list: UnrecoverableList | null) {
  const { t } = useTranslation()
  return () => {
    if (!list) return
    const folder = list.folder.replace(/\/+$/, '')
    const paths = list.items
      .filter((file) => !file.hidden && file.path)
      .map((file) => `${folder}/${file.path ?? ''}`)
    if (paths.length === 0) return
    void copyText(paths.join('\n')).then((copied) => {
      if (copied) toast({ title: t('Copied') })
    })
  }
}

export function UnrecoverableDialog({
  target,
  group,
  open,
  onOpenChange,
}: {
  target: UnrecoverableTarget
  group: HealthGroup
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const { t, i18n } = useTranslation()
  const language = i18n.language
  const desktop = useIsDesktop()
  const query = useUnrecoverable(target.id, group, open)
  const recheck = useRecheck(target.id)
  const [result, setResult] = useState<RecheckResult | null>(null)
  const titleId = useId()
  const descriptionId = useId()
  const pages = query.data?.pages ?? []
  const first = pages[0] ?? null
  const list: UnrecoverableList | null = first
    ? { ...first, items: pages.flatMap((page) => page.items) }
    : null
  const total = first ? first.kinds.reduce((sum, kind) => sum + kind.count, 0) : 0
  const hiddenContent = list?.contentHidden === true
  // Checking again took back every file: only the result is left to say.
  const cleared = list !== null && total === 0 && list.items.length === 0
  const copyPaths = useCopyPaths(list)
  const copyable = list?.items.some((file) => !file.hidden && file.path) === true

  const change = (next: boolean) => {
    if (!next) {
      setResult(null)
      recheck.reset()
    }
    onOpenChange(next)
  }

  const runRecheck = () => {
    recheck.mutate(undefined, { onSuccess: (answer) => setResult(answer) })
  }

  const sub = cleared
    ? t('{account}: no files are left on this list.', { account: target.name })
    : desktop
      ? t(
          '{account}, {n} files. They are missing or damaged in the vault and iCloud no longer has them, so they cannot be downloaded again.',
          {
            account: target.name,
            count: total,
            n: formatNumber(total),
            defaultValue_one:
              '{account}, {n} file. It is missing or damaged in the vault and iCloud no longer has it, so it cannot be downloaded again.',
          },
        )
      : t('{account}, {n} files', {
          account: target.name,
          count: total,
          n: formatNumber(total),
          defaultValue_one: '{account}, {n} file',
        })

  const header = (
    <div className={cn('flex items-start gap-3.5', desktop ? 'pr-10' : 'items-center gap-3')}>
      <HealthIcon state="lost" />
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <DialogPrimitive.Title id={titleId} className="text-lg">
          {t('Files that can no longer be retrieved from iCloud')}
        </DialogPrimitive.Title>
        <DialogPrimitive.Description
          id={descriptionId}
          className={cn('text-muted-foreground tabular-nums', desktop ? 'text-sm' : 'text-cap')}
        >
          {first ? sub : null}
        </DialogPrimitive.Description>
      </div>
    </div>
  )

  const busy = recheck.isPending
  const verifyButton =
    target.canRecheck && !cleared ? (
      <Button
        variant="primary"
        size={desktop ? 'default' : 'lg'}
        disabled={busy || !first}
        aria-busy={busy}
        onClick={runRecheck}
        className={desktop ? undefined : 'w-full'}
      >
        {busy ? (
          <SyncIcon size={18} className="animate-spin motion-reduce:animate-none" />
        ) : (
          <RetryIcon size={18} />
        )}
        {busy
          ? t('Verifying…')
          : result && result.remaining > 0
            ? t('Verify the rest')
            : t('Verify again')}
      </Button>
    ) : null
  const closeButton = (
    <DialogPrimitive.Close asChild>
      <Button variant="ghost" size={desktop ? 'default' : 'lg'} className={desktop ? '' : 'flex-1'}>
        {t('Close')}
      </Button>
    </DialogPrimitive.Close>
  )
  const copyButton =
    !hiddenContent && copyable ? (
      <Button
        variant="ghost"
        size={desktop ? 'default' : 'lg'}
        onClick={copyPaths}
        className={desktop ? '' : 'flex-1'}
      >
        <CopyIcon size={18} />
        {t('Copy paths')}
      </Button>
    ) : null

  const body = (
    <>
      {query.isError ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, query.error)}</span>
        </Alert>
      ) : null}
      {query.isPending && open ? (
        <p role="status" className="py-6 text-center text-sm text-muted-foreground">
          {t('Loading…')}
        </p>
      ) : null}
      {list && hiddenContent && !cleared ? (
        <>
          <Alert tone="neutral" icon={<EyeOffIcon size={20} />}>
            <span>
              {t(
                'You manage this account but cannot see its content, so this shows counts and kinds only: no file names, paths or thumbnails.',
              )}
            </span>
          </Alert>
          <KindRows kinds={list.kinds} language={language} />
          <p className="text-sm text-muted-foreground">
            {target.owner
              ? t(
                  'To restore them, the owner, {owner}, has to put the files back from the NAS\'s own backup, following the list on their page. After that, either of you can press "Verify again".',
                  { owner: target.owner.displayName },
                )
              : t(
                  'To restore them, the files have to be put back from the NAS\'s own backup, at the paths the owner\'s list shows. After that, press "Verify again".',
                )}
          </p>
        </>
      ) : null}
      {list && !hiddenContent && !cleared ? (
        <>
          <ul
            aria-label={t('Files that can no longer be retrieved from iCloud')}
            className="m-0 flex list-none flex-col overflow-hidden rounded-[14px] border border-border bg-card p-0"
          >
            {list.items.map((file) => (
              <FileRow key={file.fileId} file={file} language={language} />
            ))}
          </ul>
          {query.hasNextPage ? (
            <Button
              variant="ghost"
              size="sm"
              className="self-center"
              disabled={query.isFetchingNextPage}
              onClick={() => void query.fetchNextPage()}
            >
              {t('Show more')}
            </Button>
          ) : null}
          <Steps folder={list.folder} canRecheck={target.canRecheck} />
        </>
      ) : null}
      {result ? (
        <Alert
          tone={result.stillUnrecoverable === 0 && result.remaining === 0 ? 'ok' : 'neutral'}
          role="status"
        >
          <span className="flex flex-col">
            {resultLines(t, result).map((line) => (
              <span key={line}>{line}</span>
            ))}
          </span>
        </Alert>
      ) : null}
      {recheck.isError ? (
        <Alert tone="warn" role="alert" icon={<InfoCircleIcon />}>
          <span>{recheckError(t, recheck.error)}</span>
        </Alert>
      ) : null}
    </>
  )

  if (desktop) {
    return (
      <DialogPrimitive.Root open={open} onOpenChange={change}>
        <DialogContent
          showClose
          aria-labelledby={titleId}
          aria-describedby={descriptionId}
          className="max-w-[720px]"
        >
          <div className="px-6 pt-6 pb-4">{header}</div>
          <div className="flex flex-col gap-4 px-6 pb-2">{body}</div>
          <div className="flex flex-wrap items-center gap-2 px-6 pt-3 pb-6">
            {copyButton}
            <span className="flex-1" />
            {closeButton}
            {verifyButton}
          </div>
        </DialogContent>
      </DialogPrimitive.Root>
    )
  }
  return (
    <DialogPrimitive.Root open={open} onOpenChange={change}>
      <SheetContent
        aria-labelledby={titleId}
        aria-describedby={descriptionId}
        className="px-4 pb-[max(26px,env(safe-area-inset-bottom))]"
      >
        <div className="flex flex-col gap-3.5 pt-3.5">
          {header}
          {body}
          <div className="flex flex-col gap-2">
            {verifyButton}
            <div className="flex gap-2">
              {closeButton}
              {copyButton}
            </div>
          </div>
        </div>
      </SheetContent>
    </DialogPrimitive.Root>
  )
}
