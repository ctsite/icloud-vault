import { useState, type ReactNode } from 'react'
import { Trans, useTranslation } from 'react-i18next'

import { useFolderMove } from '@/api/accounts'
import { errorMessage, fieldMessage, serverText } from '@/api/errors'
import { folderMessages } from '@/api/model/accounts'
import type { AccountDetail, FolderMove, FolderMoveRow } from '@/api/types'
import {
  AlertCircleIcon,
  ArrowRightIcon,
  CheckCircleIcon,
  FolderIcon,
  RetryIcon,
  SyncIcon,
} from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { formatWhen } from '@/lib/format'

import { moveDurationText } from './text'
import { cn } from '@/lib/utils'

const mono = <span className="mono" />

/** One folder the move takes: what, from where, to where, and how far it is. */
function Rows({ move }: { move: FolderMove }) {
  const { t } = useTranslation()
  const what = (row: FolderMoveRow) =>
    row.what === 'photos' ? t('Photos') : row.what === 'files' ? t('Files') : t('Account folder')
  // The server says how far the move is, not each folder: every row shows it. An owner
  // change moves at once, so its wait reads as moving too.
  const moving = move.state === 'moving' || (move.state === 'waiting' && move.cause === 'owner')
  // Stuck half way: nobody knows which folder is where (no state per folder), so none is said.
  const state = moving
    ? t('Moving')
    : move.state === 'waiting'
      ? t('Waiting to move')
      : move.state === 'done'
        ? t('Moved')
        : move.state === 'stuck'
          ? null
          : t('Not moved')
  return (
    <ul
      aria-label={t('Folders to move')}
      className="m-0 flex w-full list-none flex-col overflow-hidden rounded-xl bg-card p-0 text-cap"
    >
      {move.rows.map((row) => (
        <li
          key={`${row.what}-${row.to}`}
          className="flex flex-wrap items-center gap-x-2.5 gap-y-1 px-3.5 py-2.5 [&+&]:border-t [&+&]:border-border"
        >
          <span className="min-w-16 shrink-0 font-semibold whitespace-nowrap">{what(row)}</span>
          <span
            className={cn(
              'mono min-w-0 break-all text-muted-foreground',
              // Moved: the old place is gone (as drawn).
              move.state === 'done' && 'line-through',
            )}
          >
            {row.from ? `${row.from}${row.entries ? '/*' : ''}` : '—'}
          </span>
          <ArrowRightIcon size={14} className="shrink-0 text-muted-foreground" />
          <span className="mono min-w-0 break-all">{row.to}</span>
          {state ? (
            <span
              className={cn(
                'ml-auto shrink-0 text-muted-foreground',
                move.state === 'done' && 'text-st-ok',
                moving && 'text-st-sync',
              )}
            >
              {state}
            </span>
          ) : null}
        </li>
      ))}
    </ul>
  )
}

function Frame({
  tone,
  icon,
  title,
  role,
  children,
  actions,
  move,
}: {
  tone: 'info' | 'ok' | 'warn' | 'err'
  icon: ReactNode
  title: string
  role?: 'status' | 'alert'
  children: ReactNode
  actions?: ReactNode
  move: FolderMove
}) {
  const id = `folder-move-${move.id}`
  return (
    <section
      role={role}
      aria-labelledby={id}
      className={cn(
        'flex flex-wrap items-start gap-x-3.5 gap-y-3 rounded-2xl px-5 py-[18px]',
        tone === 'info' && 'bg-st-sync-bg',
        tone === 'ok' && 'bg-st-ok-bg',
        tone === 'warn' && 'bg-st-warn-bg',
        tone === 'err' && 'bg-st-err-bg',
      )}
    >
      <span
        className={cn(
          'mt-0.5 shrink-0',
          tone === 'info' && 'text-st-sync',
          tone === 'ok' && 'text-st-ok',
          tone === 'warn' && 'text-st-warn',
          tone === 'err' && 'text-st-err',
        )}
      >
        {icon}
      </span>
      <div className="flex min-w-0 flex-[1_1_420px] flex-col gap-1 text-sm">
        <h2 id={id} className="text-md">
          {title}
        </h2>
        {children}
      </div>
      {actions}
      <Rows move={move} />
    </section>
  )
}

/** Another account folder for an account whose move failed (`PUT …/folder`). */
export function ChooseFolderDialog({
  account,
  open,
  onOpenChange,
  title,
}: {
  account: AccountDetail
  open: boolean
  onOpenChange: (open: boolean) => void
  /** In place of "Choose another account folder" (after a failed move). */
  title?: string
}) {
  const { t } = useTranslation()
  const { move } = useFolderMove(account.id)
  const [folder, setFolder] = useState(account.folderMove?.to ?? account.folder.path ?? '')
  const error = fieldMessage(t, move.error, 'folder')
  const other = move.error && !error ? errorMessage(t, move.error) : null
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={(next) => {
        if (!next) move.reset()
        onOpenChange(next)
      }}
      title={title ?? t('Choose another account folder')}
      description={t(
        'The account folder moves there as a whole, with its photos, files and shared albums. It has to be new or empty, under one of the folders Vault for iCloud may use.',
      )}
      footer={
        <>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {t('Cancel')}
          </Button>
          <Button
            type="submit"
            form="choose-folder"
            variant="primary"
            disabled={!folder.trim() || move.isPending}
          >
            {t('Move here')}
          </Button>
        </>
      }
    >
      <form
        id="choose-folder"
        noValidate
        onSubmit={(event) => {
          event.preventDefault()
          move.mutate(folder.trim(), { onSuccess: () => onOpenChange(false) })
        }}
      >
        <Field label={t('Account folder')} error={error ?? other}>
          <Input
            className="mono"
            spellCheck={false}
            autoComplete="off"
            value={folder}
            onChange={(event) => setFolder(event.target.value)}
          />
        </Field>
      </form>
    </ResponsiveDialog>
  )
}

/** The account's folders moving, from `folderMove`: waiting, moving, done, failed, or stuck. */
export function FolderMoveNotice({ account }: { account: AccountDetail }) {
  const { t, i18n } = useTranslation()
  const move = account.folderMove
  const { retry, dismiss } = useFolderMove(account.id)
  const [choosing, setChoosing] = useState(false)
  if (!move) return null
  const owner = account.owner?.displayName ?? ''
  const to = move.to ?? account.folder.path ?? ''
  const when = (at: string | null) => (at ? formatWhen(at, i18n.language) : '')
  const mutationError = retry.error ?? dismiss.error
  const errorLine = mutationError ? (
    <p role="alert" className="text-st-err">
      {errorMessage(t, mutationError)}
    </p>
  ) : null

  // A new owner's folder: an owner change moves at once, so waiting reads as moving too.
  if (move.cause === 'owner' && (move.state === 'waiting' || move.state === 'moving')) {
    return (
      <Frame
        move={move}
        tone="info"
        role="status"
        icon={<SyncIcon size={20} className="animate-spin motion-reduce:animate-none" />}
        title={t("Moving to the new owner's folder")}
      >
        <p>
          {t(
            "The owner changed from {before} to {after}, and the account folder moves into {after}'s folder with it. Only the folders' place changes, usually in under a minute. The account doesn't sync while it moves and goes on by itself after; its photos and files stay in view on the site.",
            {
              before: move.ownerBefore?.displayName ?? '—',
              after: move.ownerAfter?.displayName ?? owner,
            },
          )}
        </p>
        <p className="text-cap text-muted-foreground tabular-nums">
          {move.startedAt
            ? t(
                'Began {when}. If it cannot move, it stays in its old place and syncs as usual, and this says why and what to do.',
                { when: when(move.startedAt) },
              )
            : t(
                'If it cannot move, it stays in its old place and syncs as usual, and this says why and what to do.',
              )}
        </p>
      </Frame>
    )
  }

  if (move.state === 'waiting') {
    const notBefore = move.notBefore ? when(move.notBefore) : null
    return (
      <Frame
        move={move}
        tone="info"
        icon={<FolderIcon size={20} />}
        title={
          move.cause === 'upgrade'
            ? t("This account's folders will move into an account folder")
            : t("This account's folders will move")
        }
      >
        {move.cause === 'upgrade' ? (
          <p>
            <Trans
              i18nKey="From this version on, each iCloud account has an account folder, in its owner's folder and named after the Apple ID: <mono>{to}</mono>, with the photos, files and shared albums in its <mono>photos</mono>, <mono>files</mono> and <mono>shared-albums</mono>. Only the folders' place changes: nothing is copied or downloaded again."
              values={{ to }}
              components={{ mono }}
            />
          </p>
        ) : (
          <p>
            <Trans
              i18nKey="They move to <mono>{to}</mono>. Only the folders' place changes: nothing is copied or downloaded again."
              values={{ to }}
              components={{ mono }}
            />
          </p>
        )}
        {move.stays ? (
          <p>
            <Trans
              i18nKey="<mono>{path}</mono> stays, as {owner}'s folder."
              values={{ path: move.stays, owner }}
              components={{ mono }}
            />
          </p>
        ) : null}
        <p>
          {move.waitsForUpgrade
            ? notBefore
              ? t(
                  "Just upgraded: they move once it's certain the older version won't come back, after {time} and before this account's next sync. Until then it syncs as usual.",
                  { time: notBefore },
                )
              : t(
                  "Just upgraded: they move once it's certain the older version won't come back, before this account's next sync. Until then it syncs as usual.",
                )
            : notBefore
              ? t(
                  "They move after {time}, before this account's next sync. Until then it syncs as usual.",
                  { time: notBefore },
                )
              : t("They move before this account's next sync. Until then it syncs as usual.")}
        </p>
      </Frame>
    )
  }

  if (move.state === 'moving') {
    return (
      <Frame
        move={move}
        tone="info"
        role="status"
        icon={<SyncIcon size={20} className="animate-spin motion-reduce:animate-none" />}
        title={
          move.cause === 'upgrade'
            ? t('Moving into the account folder')
            : t("Moving this account's folders")
        }
      >
        <p>
          {t(
            "Only the folders' place changes, usually in under a minute. The account doesn't sync while it moves and goes on by itself after; its photos and files stay in view on the site.",
          )}
        </p>
        {move.startedAt ? (
          <p className="text-cap text-muted-foreground tabular-nums">
            {t('Began {when}. If it stops half way, it goes on at the next start.', {
              when: when(move.startedAt),
            })}
          </p>
        ) : null}
      </Frame>
    )
  }

  if (move.state === 'done') {
    return (
      <Frame
        move={move}
        tone="ok"
        icon={<CheckCircleIcon size={20} />}
        title={
          move.cause === 'upgrade'
            ? t('Moved into the account folder')
            : t("This account's folders moved")
        }
        actions={
          // Putting the notice away, trying again and choosing are the owner's and the
          // administrators' (a viewer reads the notice only).
          account.canManage ? (
            <Button
              className="shrink-0 rounded-full max-md:h-11"
              disabled={dismiss.isPending}
              onClick={() => dismiss.mutate()}
            >
              {t('Got it')}
            </Button>
          ) : null
        }
      >
        <p>
          <Trans
            i18nKey="The photos and files are now in <mono>{to}</mono>, and syncing goes on as usual; shared albums go into its <mono>shared-albums</mono>."
            values={{ to }}
            components={{ mono }}
          />
        </p>
        <p>
          {t(
            'Backup jobs on the NAS, shortcuts to shared folders or other programs that still point at the old place need the new one.',
          )}
        </p>
        <p className="text-cap text-muted-foreground tabular-nums">
          {move.finishedAt && move.durationMs !== null
            ? t("Moved {when}, in {duration}. It's in the audit log and this account's history.", {
                when: when(move.finishedAt),
                duration: moveDurationText(t, move.durationMs),
              })
            : t("It's in the audit log and this account's history.")}
        </p>
        {errorLine}
      </Frame>
    )
  }

  // Failed, or stuck half way (no mockup: the failed look, the reason, that it doesn't sync).
  const reason = move.reason
  const stuck = move.state === 'stuck'
  // A stuck move's reason is the notification's sentence (it points to this page and says
  // again that it doesn't sync): here the page says it once in its own words.
  const why =
    reason && !stuck
      ? serverText(t, folderMessages[reason.code], { path: '', name: '', ...reason.args })
      : null
  return (
    <Frame
      move={move}
      tone={stuck ? 'err' : 'warn'}
      role="alert"
      icon={<AlertCircleIcon size={20} />}
      title={
        stuck
          ? t("This account's folders stopped moving half way")
          : move.cause === 'upgrade'
            ? t("Didn't move into the account folder")
            : t("This account's folders didn't move")
      }
      actions={
        stuck || !account.canManage ? null : (
          <div className="flex w-full flex-wrap justify-end gap-2 pt-1.5">
            <Button
              variant="ghost"
              className="rounded-full max-md:h-11"
              aria-haspopup="dialog"
              onClick={() => setChoosing(true)}
            >
              {t('Choose another account folder')}
            </Button>
            <Button
              variant="primary"
              className="rounded-full max-md:h-11"
              disabled={retry.isPending}
              onClick={() => retry.mutate()}
            >
              <RetryIcon />
              {t('Try again')}
            </Button>
            <ChooseFolderDialog account={account} open={choosing} onOpenChange={setChoosing} />
          </div>
        )
      }
    >
      {why ? (
        <p>
          <Trans
            i18nKey="<strong>Why:</strong> {why}"
            values={{ why }}
            components={{ strong: <strong className="font-semibold" /> }}
          />
        </p>
      ) : null}
      {stuck ? (
        <>
          <p>
            {t(
              "It couldn't be undone, so this account doesn't sync until its folders are put right. Its photos and files stay in view on the site.",
            )}
          </p>
          <p>
            <Trans
              i18nKey="<strong>What to do:</strong> an administrator looks at the folders on the NAS with <mono>icloud-vault account folders list</mono> and puts them right."
              components={{ strong: <strong className="font-semibold" />, mono }}
            />
          </p>
        </>
      ) : (
        <p>{t('The photos and files stayed where they were, and it syncs as usual.')}</p>
      )}
      {move.finishedAt ? (
        <p className="text-cap text-muted-foreground tabular-nums">
          {owner
            ? t('Found {when}; the owner {owner} and the administrators were told.', {
                when: when(move.finishedAt),
                owner,
              })
            : t('Found {when}; the administrators were told.', { when: when(move.finishedAt) })}
        </p>
      ) : null}
      {errorLine}
    </Frame>
  )
}
