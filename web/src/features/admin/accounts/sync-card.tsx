/**
 * The current sync: its four stages, how far it is, the speed and the time
 * left, the file being written, and pause, resume and cancel. The event
 * stream keeps it live (it writes `sync.progress` into the account's cache).
 */
import { useId } from 'react'
import { useTranslation } from 'react-i18next'

import { syncStages } from './format'
import { useNextRunText } from './hooks'
import { CardSection } from './parts'
import { foldersBusy, stageLabel, startedLine, timeLeftText } from './text'

import { useSyncControl } from '@/api/accounts'
import { errorMessage } from '@/api/errors'
import type { AccountDetail, SyncProgress } from '@/api/types'
import { CheckIcon, PauseIcon, PlayIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Progress } from '@/components/ui/progress'
import { Pill } from '@/components/ui/status'
import { toast } from '@/components/ui/toast'
import { formatBytes, formatNumber, formatTime } from '@/lib/format'
import { cn } from '@/lib/utils'

/** The stages of a run: the files' one only for an account that backs them up. */
function Stages({ sync, withFiles }: { sync: SyncProgress; withFiles: boolean }) {
  const { t } = useTranslation()
  const stages = syncStages.filter((s) => s !== 'files' || withFiles || sync.stage === 'files')
  const current = stages.indexOf(sync.stage)
  const files = sync.files
  return (
    <ol
      aria-label={t('Stages')}
      className="grid grid-cols-[repeat(auto-fit,minmax(min(120px,100%),1fr))] gap-2"
    >
      {stages.map((stage, index) => {
        const done = index < current
        const now = index === current
        const value =
          done || (now && sync.stage !== 'downloading' && sync.stage !== 'files')
            ? 100
            : now && sync.stage === 'files'
              ? files?.total
                ? (files.done / files.total) * 100
                : 0
              : now && sync.total
                ? (sync.done / sync.total) * 100
                : 0
        const label = stageLabel(t, stage)
        return (
          <li key={stage} aria-current={now ? 'step' : undefined} className="flex flex-col gap-1.5">
            <Progress value={value} tone={done ? 'brand' : 'sync'} />
            <span
              className={cn(
                'flex items-center gap-1 text-cap',
                done && 'font-semibold',
                now && 'font-semibold text-st-sync',
                !done && !now && 'text-muted-foreground',
              )}
            >
              {done ? <CheckIcon size={16} className="text-st-ok" /> : null}
              {label}
              <span className="sr-only">
                {done ? t('Done', { context: 'stage' }) : now ? t('In progress') : t('Not yet')}
              </span>
            </span>
          </li>
        )
      })}
    </ol>
  )
}

function Stat({ label, value }: { label: string; value: string }) {
  return (
    <div>
      <p className="text-cap text-muted-foreground">{label}</p>
      <p className="text-lg tabular-nums">{value}</p>
    </div>
  )
}

/** What happens when nothing runs: when the next run is, and "Sync now". */
function Idle({ account }: { account: AccountDetail }) {
  const { t } = useTranslation()
  const control = useSyncControl(account.id)
  const next = useNextRunText(account)
  // An account stopped after failures is retried from the notice at the top; one whose
  // folders are moving waits for the move (the notice at the top says so).
  const move = account.folderMove
  const moving = move?.state === 'moving' || (move?.state === 'waiting' && move.cause === 'owner')
  const canStart =
    account.canManage &&
    !foldersBusy(account) &&
    (account.status === 'ok' || account.status === 'new')
  const line = moving
    ? t('No sync is running: the folders are moving, and syncing goes on by itself afterwards.')
    : move?.state === 'stuck'
      ? t("Syncing waits until the account's folders are put right.")
      : account.status === 'disabled'
        ? t('This account is turned off: not scheduled, and can’t be synced by hand.')
        : account.status === 'needs_reauth'
          ? t('Apple’s sign-in expired. Syncing goes on by itself after signing in again.')
          : account.status === 'error'
            ? t('Syncing stopped after repeated failures.')
            : account.schedule.enabled && account.nextRunAt
              ? t('No sync is running. Next run: {when}.', { when: next })
              : t('No sync is running, and none is scheduled.')
  return (
    <>
      <div className="flex flex-wrap items-center gap-3">
        <p className="min-w-0 flex-[1_1_280px] text-sm text-muted-foreground">{line}</p>
        {canStart ? (
          <Button
            size="sm"
            disabled={control.isPending}
            onClick={() =>
              control.mutate('start', {
                onSuccess: () => toast({ title: t('{name} is syncing.', { name: account.name }) }),
              })
            }
          >
            {t('Sync now')}
          </Button>
        ) : null}
      </div>
      {control.isError ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, control.error)}</span>
        </Alert>
      ) : null}
    </>
  )
}

function Running({ account, sync }: { account: AccountDetail; sync: SyncProgress }) {
  const { t } = useTranslation()
  const control = useSyncControl(account.id)
  const paused = sync.state === 'paused'
  const downloaded =
    sync.total === null
      ? t('Counting')
      : t('{done} / {total}', { done: formatNumber(sync.done), total: formatNumber(sync.total) })
  const speed =
    !paused && sync.bytesPerSecond !== null
      ? t('{size}/s', { size: formatBytes(sync.bytesPerSecond) })
      : '—'
  const left = paused
    ? t('Paused', { context: 'sync' })
    : sync.secondsLeft !== null
      ? timeLeftText(t, sync.secondsLeft)
      : '—'
  return (
    <>
      <Stages sync={sync} withFiles={account.files?.enabled === true} />
      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(150px,100%),1fr))] gap-4">
        <Stat label={t('Downloaded')} value={downloaded} />
        {sync.files ? (
          <Stat
            label={t('Files of iCloud Drive')}
            value={
              sync.files.total === null
                ? t('Counting')
                : t('{done} / {total}', {
                    done: formatNumber(sync.files.done),
                    total: formatNumber(sync.files.total),
                  })
            }
          />
        ) : null}
        <Stat label={t('Speed')} value={speed} />
        <Stat label={t('Time left')} value={left} />
      </div>
      <div className="flex flex-wrap items-center gap-3 border-t border-border pt-3.5">
        <p className="min-w-0 flex-[1_1_280px] text-sm text-muted-foreground">
          {sync.currentFile ? (
            <>
              {t('Current file')}{' '}
              <span className="mono break-all text-foreground">{sync.currentFile}</span>
            </>
          ) : paused ? (
            t('Paused. Resume to go on from where it stopped.')
          ) : (
            stageLabel(t, sync.stage)
          )}
        </p>
        {account.canManage ? (
          <span className="flex gap-2">
            {paused ? (
              <Button
                size="sm"
                disabled={control.isPending}
                onClick={() => control.mutate('resume')}
              >
                <PlayIcon size={16} />
                {t('Resume')}
              </Button>
            ) : (
              <Button
                size="sm"
                disabled={control.isPending}
                onClick={() => control.mutate('pause')}
              >
                <PauseIcon size={16} />
                {t('Pause')}
              </Button>
            )}
            <Button
              variant="ghost"
              size="sm"
              disabled={control.isPending}
              onClick={() =>
                control.mutate('cancel', {
                  onSuccess: () => toast({ title: t('The sync was cancelled.') }),
                })
              }
            >
              {t('Cancel', { context: 'sync' })}
            </Button>
          </span>
        ) : null}
      </div>
      {control.isError ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, control.error)}</span>
        </Alert>
      ) : null}
    </>
  )
}

export function CurrentSyncCard({
  account,
  headingId,
}: {
  account: AccountDetail
  /** Its heading's id, for links to it (backup health's "See the current sync"). */
  headingId?: string
}) {
  const { t } = useTranslation()
  const ownId = useId()
  const id = headingId ?? ownId
  const sync = account.sync
  return (
    <CardSection
      id={id}
      title={t('Current sync')}
      className="gap-[18px] px-[22px] py-5"
      action={
        sync ? (
          <span className="flex flex-wrap items-center justify-end gap-2">
            {sync.state === 'paused' ? (
              <Pill tone="off">{t('Paused', { context: 'sync' })}</Pill>
            ) : null}
            <span className="text-cap text-muted-foreground tabular-nums">
              {startedLine(t, sync, formatTime(sync.startedAt))}
            </span>
          </span>
        ) : undefined
      }
    >
      {sync ? <Running account={account} sync={sync} /> : <Idle account={account} />}
    </CardSection>
  )
}
