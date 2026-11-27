import { useQueryClient } from '@tanstack/react-query'
import { useEffect, useState, type ReactNode } from 'react'
import { Trans, useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { errorMessage } from '@/api/errors'
import { freeSpaceKeys, useDismissRun, useFreeSpaceRun, useRunAction } from '@/api/free-space'
import type { FreeSpaceRun, NotMoved } from '@/api/types'
import {
  CheckIcon,
  ClockIcon,
  CloseIcon,
  KeyIcon,
  PauseIcon,
  PhoneIcon,
  SyncIcon,
} from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Progress } from '@/components/ui/progress'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { ErrorState, Skeleton } from '@/components/ui/states'
import { formatBytes, formatDay, formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

import { daysAfter, formatDuration } from './flow'
import { useHeadingFocus } from './hooks'
import { AccountBadge, FlowFrame } from './layout'
import { paths } from '@/app/paths'

function accountPath(id: string): string {
  return paths.account(id)
}

/** Step 5 and its result: the countdown, the batches, then what happened. */
export function RunView({
  runId,
  onRetry,
  onChooseAgain,
}: {
  runId: string
  onRetry: (run: FreeSpaceRun) => void
  onChooseAgain: (run: FreeSpaceRun) => void
}) {
  const { t } = useTranslation()
  const query = useFreeSpaceRun(runId)
  const run = query.data
  const phase = run ? (run.state === 'stopping' ? 'running' : run.state) : 'loading'
  useHeadingFocus(phase)
  const title = t('Free up iCloud storage')
  const frame = (children: ReactNode, name?: string) => (
    <FlowFrame
      title={title}
      step={null}
      narrow
      headerEnd={name ? <AccountBadge name={name} /> : null}
      phoneEnd={name ? <AccountBadge name={name} /> : <span />}
      back={run ? { label: t('Back to the account'), to: accountPath(run.account.id) } : undefined}
    >
      {children}
    </FlowFrame>
  )
  if (query.isError) {
    return frame(
      <ErrorState as="h1" title={t("Couldn't show this run")}>
        {errorMessage(t, query.error)}
      </ErrorState>,
    )
  }
  if (!run) return frame(<Skeleton className="h-64 rounded-xl" />)
  const name = run.account.name
  switch (run.state) {
    case 'countdown':
      return frame(<Countdown run={run} />, name)
    case 'running':
    case 'stopping':
      return frame(<Running run={run} />, name)
    case 'cancelled':
      return frame(<Cancelled run={run} onChooseAgain={() => onChooseAgain(run)} />, name)
    case 'finished':
      return frame(
        run.outcome === 'partial' ? (
          <Partial run={run} onRetry={() => onRetry(run)} />
        ) : (
          <Done run={run} />
        ),
        name,
      )
  }
}

/** Ten seconds before anything moves; the big button cancels. */
function Countdown({ run }: { run: FreeSpaceRun }) {
  const { t } = useTranslation()
  const client = useQueryClient()
  const action = useRunAction(run.id)
  const startsAt = Date.parse(run.startsAt)
  const total = Math.max(1, Math.round((startsAt - Date.parse(run.createdAt)) / 1000))
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 250)
    return () => clearInterval(timer)
  }, [])
  const left = Math.max(0, Math.ceil((startsAt - now) / 1000))
  useEffect(() => {
    // The countdown is over: the server has started moving.
    if (left === 0) void client.invalidateQueries({ queryKey: freeSpaceKeys.run(run.id) })
  }, [left, client, run.id])
  const circumference = 2 * Math.PI * 52
  const photos = formatNumber(run.total)
  return (
    <div className="flex flex-col items-center gap-[22px] text-center">
      <div
        role="img"
        aria-label={t('Starts in {n} seconds', {
          count: left,
          n: left,
          defaultValue_one: 'Starts in {n} second',
        })}
        className="relative size-40"
      >
        <svg viewBox="0 0 120 120" className="size-full" aria-hidden="true">
          <circle cx="60" cy="60" r="52" fill="none" strokeWidth="8" className="stroke-muted-2" />
          <circle
            cx="60"
            cy="60"
            r="52"
            fill="none"
            strokeWidth="8"
            strokeLinecap="round"
            transform="rotate(-90 60 60)"
            strokeDasharray={circumference}
            strokeDashoffset={circumference * (1 - left / total)}
            className="stroke-st-warn-dot"
          />
        </svg>
        <span
          aria-hidden="true"
          className="absolute inset-0 grid place-items-center text-[58px] leading-none font-semibold tabular-nums"
        >
          {left}
        </span>
      </div>
      <div className="flex flex-col gap-2">
        <h1 className="text-xl tabular-nums">
          {t('Moving {photos} photos in {n} seconds', {
            count: left,
            n: left,
            photos,
            defaultValue_one: 'Moving {photos} photos in {n} second',
          })}
        </h1>
        <p className="text-body text-muted-foreground">
          {t("Nothing has been moved yet. If you've changed your mind, just cancel now.")}
        </p>
      </div>
      {action.error ? (
        <Alert tone="err" role="alert" className="text-left">
          <span>{errorMessage(t, action.error)}</span>
        </Alert>
      ) : null}
      <Button
        variant="secondary"
        size="lg"
        className="h-14 min-w-[240px] text-[17px] max-md:w-full"
        disabled={action.isPending}
        onClick={() => action.mutate('cancel')}
      >
        {t("Cancel, don't move them")}
      </Button>
    </div>
  )
}

function batchesDone(run: FreeSpaceRun): { count: number; moved: number } {
  const done = run.batches.filter((batch) => batch.state === 'done')
  return { count: done.length, moved: done.reduce((sum, batch) => sum + batch.moved, 0) }
}

/** Batches of 200, each waiting for iCloud; Stop ends after the batch in flight. */
function Running({ run }: { run: FreeSpaceRun }) {
  const { t } = useTranslation()
  const action = useRunAction(run.id)
  const current = run.batches.find(
    (batch) => batch.state === 'sending' || batch.state === 'retrying',
  )
  const done = batchesDone(run)
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(timer)
  }, [])
  const moved = formatNumber(run.moved)
  const total = formatNumber(run.total)
  const stopping = run.stopRequested
  return (
    <>
      <div className="flex flex-col gap-2">
        <h1 className="text-xl">{t("Moving to iCloud's Recently Deleted")}</h1>
        {run.retryOf ? (
          <p className="text-cap text-muted-foreground">
            {t('Trying again what an earlier run left in iCloud')}
          </p>
        ) : null}
        <p className="text-body text-muted-foreground">
          {t(
            'In batches of {size}; each batch waits for iCloud to confirm before the next is sent. You can leave this page; the run goes on.',
            { size: formatNumber(run.batchSize) },
          )}
        </p>
      </div>
      <section
        aria-label={t('Progress')}
        className="flex flex-col gap-4 rounded-xl border border-border bg-card px-6 py-[22px] max-md:px-4"
      >
        <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
          <p className="text-[40px] leading-[44px] font-semibold tabular-nums">{moved}</p>
          <p className="flex-1 text-sm text-muted-foreground tabular-nums">
            {t('/ {total} photos moved', { total })}
          </p>
          {current ? (
            <p className="text-sm text-muted-foreground tabular-nums">
              {t('Batch {n} of {total}', {
                n: current.number,
                total: run.batches.length,
              })}
            </p>
          ) : null}
        </div>
        <Progress
          size="lg"
          value={run.total > 0 ? (run.moved / run.total) * 100 : 0}
          label={t('Photos moved')}
          valueText={t('{moved} of {total}', { moved, total })}
        />
        <ul aria-live="polite" className="m-0 flex list-none flex-col gap-1.5 p-0 text-sm">
          {done.count > 0 ? (
            <li className="flex gap-2.5">
              <CheckIcon size={18} className="mt-0.5 flex-none text-st-ok" />
              <span className="tabular-nums">
                {done.count === 1
                  ? t('Batch 1 done, {n} photos', { n: formatNumber(done.moved) })
                  : t('Batches 1–{last} done, {n} photos', {
                      last: done.count,
                      n: formatNumber(done.moved),
                    })}
              </span>
            </li>
          ) : null}
          {current ? (
            <li className="flex gap-2.5">
              {current.state === 'retrying' ? (
                <ClockIcon size={18} className="mt-0.5 flex-none text-st-warn" />
              ) : (
                <span
                  aria-hidden="true"
                  className="mx-[5px] mt-[7px] size-2 flex-none rounded-full bg-primary"
                />
              )}
              <span className="font-semibold tabular-nums">
                {current.state === 'retrying' && current.retryAt
                  ? t(
                      'Batch {n}: iCloud is busy; sending again in {seconds} s (try {attempt} of 3)',
                      {
                        n: current.number,
                        seconds: Math.max(0, Math.ceil((Date.parse(current.retryAt) - now) / 1000)),
                        attempt: current.attempts + 1,
                      },
                    )
                  : t('Batch {n}, waiting for iCloud', { n: current.number })}
              </span>
            </li>
          ) : null}
        </ul>
        <div className="flex flex-wrap items-center gap-x-4 gap-y-2.5 border-t border-border pt-3.5">
          <p className="flex-[1_1_360px] text-sm text-muted-foreground">
            {stopping
              ? t(
                  'Stopping once this batch is done. What has moved can be recovered on the devices under Recently Deleted for 30 days.',
                )
              : t(
                  'Stop ends the run once this batch is done. What has moved can be recovered on the devices under Recently Deleted for 30 days.',
                )}
          </p>
          <Button
            variant="secondary"
            className="max-md:h-11 max-md:w-full"
            disabled={stopping || action.isPending}
            onClick={() => action.mutate('stop')}
          >
            <PauseIcon size={16} />
            {stopping ? t('Stopping…') : t('Stop')}
          </Button>
        </div>
        {action.error ? (
          <Alert tone="err" role="alert">
            <span>{errorMessage(t, action.error)}</span>
          </Alert>
        ) : null}
      </section>
    </>
  )
}

function ResultIcon({ tone, children }: { tone: 'ok' | 'warn' | 'off'; children: ReactNode }) {
  return (
    <span
      aria-hidden="true"
      className={cn(
        'grid size-[72px] place-items-center rounded-[22px] [&>svg]:size-10',
        tone === 'ok' && 'bg-st-ok-bg text-st-ok',
        tone === 'warn' && 'bg-st-warn-bg text-st-warn',
        tone === 'off' && 'bg-st-off-bg text-st-off',
      )}
    >
      {children}
    </span>
  )
}

function clearsDate(run: FreeSpaceRun): string {
  return formatDay(run.clearsAt ?? daysAfter(run.finishedAt ?? Date.now(), 30))
}

/** Everything moved (or skipped because iCloud no longer had it). */
function Done({ run }: { run: FreeSpaceRun }) {
  const { t } = useTranslation()
  const dismiss = useDismissRun()
  const skipped = run.notMoved.reduce((sum, row) => sum + row.count, 0)
  const duration =
    run.finishedAt !== null
      ? formatDuration(t, Date.parse(run.finishedAt) - Date.parse(run.startsAt))
      : ''
  const n = formatNumber(run.moved)
  const date = clearsDate(run)
  const leave = () => dismiss.mutate(run.id)
  return (
    <>
      <div className="flex flex-col gap-[18px]">
        <ResultIcon tone="ok">
          <CheckIcon strokeWidth={2} />
        </ResultIcon>
        <div role="status" className="flex flex-col gap-2">
          <h1 className="text-xl tabular-nums">
            {run.moved === 1
              ? t("Moved {n} photo to iCloud's Recently Deleted", { n })
              : t("Moved {n} photos to iCloud's Recently Deleted", { n })}
          </h1>
          <p className="text-body text-muted-foreground tabular-nums">
            {skipped === 0
              ? t('Took {duration}; nothing was skipped.', { duration })
              : t('Took {duration}; {n} skipped.', { duration, n: formatNumber(skipped) })}
          </p>
        </div>
      </div>
      <dl className="m-0 flex flex-col rounded-xl border border-border bg-card py-1.5">
        <ResultRow term={t('iCloud storage')}>
          <Trans
            i18nKey="<strong>About {size} freed by {date}</strong>, when iCloud clears Recently Deleted"
            values={{ size: formatBytes(run.movedBytes), date }}
            components={{ strong: <span className="font-semibold" /> }}
          />
        </ResultRow>
        <ResultRow term={t('Vault')}>
          {t('All {n} are still here, stored “only in the vault”', { n })}
        </ResultRow>
        <ResultRow term={t('Skipped')}>
          {skipped === 0
            ? t('{n} photos', { count: 0, n: formatNumber(0), defaultValue_one: '{n} photo' })
            : t('{n} no longer in iCloud', { n: formatNumber(skipped) })}
        </ResultRow>
      </dl>
      <Alert tone="warn" icon={<PhoneIcon />}>
        <p className="text-sm">
          {t(
            'To get them back, restore them by {date} under Photos › Recently Deleted on an iPhone, iPad or Mac; at the next sync their storage changes back to “in the vault and iCloud”.',
            { date },
          )}
        </p>
      </Alert>
      <div className="flex flex-wrap gap-2.5 max-md:flex-col">
        <Button variant="primary" size="lg" asChild>
          <Link to={accountPath(run.account.id)} onClick={leave}>
            {t('Back to the account')}
          </Link>
        </Button>
        <Button variant="ghost" size="lg" asChild>
          <Link to="/left-icloud" onClick={leave}>
            {t('See these photos')}
          </Link>
        </Button>
      </div>
    </>
  )
}

function ResultRow({ term, children }: { term: string; children: ReactNode }) {
  return (
    <div className="flex gap-4 px-[22px] py-3.5 [&+&]:border-t [&+&]:border-border max-md:flex-col max-md:gap-0.5 max-md:px-4">
      <dt className="w-[110px] flex-none text-sm text-muted-foreground">{term}</dt>
      <dd className="m-0 text-sm tabular-nums">{children}</dd>
    </div>
  )
}

/** Some moved, some not: why, and "try the remaining again". */
function Partial({ run, onRetry }: { run: FreeSpaceRun; onRetry: () => void }) {
  const { t } = useTranslation()
  const dismiss = useDismissRun()
  const [log, setLog] = useState(false)
  const notMoved = run.notMoved.reduce((sum, row) => sum + row.count, 0)
  const retryable = run.notMoved
    .filter((row) => row.retryable)
    .reduce((sum, row) => sum + row.count, 0)
  const moved = formatNumber(run.moved)
  const date = clearsDate(run)
  return (
    <>
      <div className="flex flex-col gap-[18px]">
        <ResultIcon tone="warn">
          <PauseIcon strokeWidth={2} />
        </ResultIcon>
        <div role="alert" className="flex flex-col gap-2">
          <h1 className="text-xl tabular-nums">
            {t('Moved {moved}; {left} were not moved', {
              moved,
              left: formatNumber(notMoved),
            })}
          </h1>
          <p className="text-body text-muted-foreground tabular-nums">
            {run.moved > 0
              ? t(
                  "The {n} moved are in iCloud's Recently Deleted; about {size} is freed by {date}.",
                  { n: moved, size: formatBytes(run.movedBytes), date },
                )
              : t('Nothing was moved; everything is still in iCloud.')}
          </p>
        </div>
      </div>
      <section
        aria-labelledby="fs-why"
        className="flex flex-col rounded-xl border border-border bg-card py-1.5"
      >
        <h2 id="fs-why" className="px-[22px] pt-3 pb-1.5 text-md max-md:px-4">
          {t("Why some weren't moved")}
        </h2>
        {run.notMoved.map((row) => (
          <Reason key={row.reason} row={row} run={run} />
        ))}
      </section>
      {run.notMoved.some((row) => row.reason === 'signed_out') ? (
        <Alert tone="warn" icon={<KeyIcon />}>
          <div className="flex flex-1 flex-wrap items-center gap-x-4 gap-y-2">
            <p className="flex-[1_1_260px] text-sm">
              {t(
                "Apple's sign-in for {account} expired while photos were moving. Sign in again first; then try the rest again.",
                { account: run.account.name },
              )}
            </p>
            <Button variant="secondary" size="sm" asChild>
              <Link to={`/accounts/${encodeURIComponent(run.account.id)}/verify`}>
                {t('Sign in again')}
              </Link>
            </Button>
          </div>
        </Alert>
      ) : null}
      {run.moved > 0 ? (
        <Alert tone="warn" icon={<PhoneIcon />}>
          <p className="text-sm tabular-nums">
            {t(
              'The {n} moved can be restored by {date} under Recently Deleted on an iPhone, iPad or Mac.',
              { n: moved, date },
            )}
          </p>
        </Alert>
      ) : null}
      <div className="flex flex-wrap gap-2.5 max-md:flex-col">
        {retryable > 0 ? (
          <Button
            variant="primary"
            size="lg"
            onClick={() => {
              dismiss.mutate(run.id)
              onRetry()
            }}
          >
            {t('Try the remaining {n} again', { n: formatNumber(retryable) })}
          </Button>
        ) : null}
        <Button variant="secondary" size="lg" onClick={() => setLog(true)}>
          {t('View log')}
        </Button>
        <Button variant="ghost" size="lg" asChild>
          <Link to={accountPath(run.account.id)} onClick={() => dismiss.mutate(run.id)}>
            {t('Back to the account')}
          </Link>
        </Button>
      </div>
      <LogDialog run={run} open={log} onOpenChange={setLog} />
    </>
  )
}

function Reason({ row, run }: { row: NotMoved; run: FreeSpaceRun }) {
  const { t } = useTranslation()
  const n = formatNumber(row.count)
  // Busy has more than one cause: three busy answers, or iCloud asking to wait longer than the run can.
  const busyTries = run.batches.find((batch) => batch.number === row.batch)?.attempts ?? 0
  const [icon, title, detail] =
    row.reason === 'busy'
      ? [
          <ClockIcon key="i" className="text-st-warn" />,
          t('{n} photos: iCloud kept answering busy', { n }),
          busyTries >= 3
            ? t(
                'Stopped at batch {batch}: still busy after three tries, so the run stopped. Trying again later is enough.',
                { batch: row.batch ?? 0 },
              )
            : t(
                'Stopped at batch {batch}: iCloud asked to wait longer than a run waits, so it stopped. Trying again later is enough.',
                { batch: row.batch ?? 0 },
              ),
        ]
      : row.reason === 'stopped'
        ? [
            <PauseIcon key="i" className="text-muted-foreground" />,
            t('{n} photos: you stopped the run', { n }),
            row.batch
              ? t('It stopped after batch {batch}; these are still in iCloud.', {
                  batch: row.batch,
                })
              : t('It stopped before the first batch; these are still in iCloud.'),
          ]
        : row.reason === 'signed_out'
          ? [
              <KeyIcon key="i" className="text-st-warn" />,
              t('{n} photos: the Apple sign-in expired', { n }),
              t(
                'The run stopped there, and these are still in iCloud. Sign in to Apple again, then try the rest again.',
              ),
            ]
          : row.reason === 'changed'
            ? [
                <SyncIcon key="i" className="text-muted-foreground" />,
                t('{n} photos: changed since they were chosen', { n }),
                t(
                  'They changed in iCloud, or their files in the vault did, so they were not sent. They stay in iCloud; the next sync takes the change in.',
                ),
              ]
            : [
                <CloseIcon key="i" className="text-muted-foreground" />,
                t('{n} photos: no longer in iCloud', { n }),
                t(
                  'You may have deleted them on a device already; the vault still has them, so there is nothing to do.',
                ),
              ]
  return (
    <div className="flex gap-3.5 border-t border-border px-[22px] py-3 max-md:px-4">
      <span className="mt-0.5 flex-none [&>svg]:size-5">{icon}</span>
      <div>
        <p className="text-sm font-semibold tabular-nums">{title}</p>
        <p className="text-sm text-muted-foreground">{detail}</p>
      </div>
    </div>
  )
}

function clock(value: string): string {
  return new Intl.DateTimeFormat(undefined, {
    hour: '2-digit',
    minute: '2-digit',
    second: '2-digit',
    hourCycle: 'h23',
  }).format(new Date(value))
}

/** What the run did, batch by batch. */
function LogDialog({
  run,
  open,
  onOpenChange,
}: {
  run: FreeSpaceRun
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const { t } = useTranslation()
  const lines: { at: string | null; text: string; tone?: 'warn' }[] = [
    {
      at: run.createdAt,
      text: t('Countdown started for {n} photos', { n: formatNumber(run.total) }),
    },
    ...run.batches.map((batch) => {
      const n = batch.number
      if (batch.state === 'done') {
        return {
          at: batch.finishedAt,
          text:
            batch.gone > 0
              ? t('Batch {n}: {moved} moved, {gone} no longer in iCloud', {
                  n,
                  moved: formatNumber(batch.moved),
                  gone: formatNumber(batch.gone),
                })
              : t('Batch {n}: {moved} moved', { n, moved: formatNumber(batch.moved) }),
        }
      }
      if (batch.state === 'busy') {
        return {
          at: batch.finishedAt,
          text: t('Batch {n}: iCloud answered busy {attempts} times; not moved', {
            n,
            attempts: batch.attempts,
          }),
          tone: 'warn' as const,
        }
      }
      return { at: null, text: t('Batch {n}: not sent', { n }) }
    }),
    {
      at: run.finishedAt,
      text: run.stopRequested ? t('Stopped') : t('Ended', { context: 'run' }),
    },
  ]
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={onOpenChange}
      title={t('Log of this run')}
      description={t('{account}, started {date}', {
        account: run.account.name,
        date: formatDay(run.createdAt),
      })}
      footer={
        <Button variant="secondary" onClick={() => onOpenChange(false)}>
          {t('Done')}
        </Button>
      }
    >
      <ol className="m-0 flex list-none flex-col rounded-xl border border-border p-0">
        {lines.map((line, index) => (
          <li
            // Lines are positional.
            key={index}
            className="flex gap-3 px-4 py-2 text-sm tabular-nums [&+&]:border-t [&+&]:border-border"
          >
            <span className="w-[72px] flex-none text-muted-foreground">
              {line.at ? clock(line.at) : '—'}
            </span>
            <span className={cn(line.tone === 'warn' && 'text-st-warn')}>{line.text}</span>
          </li>
        ))}
      </ol>
    </ResponsiveDialog>
  )
}

/** Cancelled during the countdown: nothing moved. */
function Cancelled({ run, onChooseAgain }: { run: FreeSpaceRun; onChooseAgain: () => void }) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  return (
    <>
      <div className="flex flex-col gap-[18px]">
        <ResultIcon tone="off">
          <CloseIcon strokeWidth={2} />
        </ResultIcon>
        <div role="status" className="flex flex-col gap-2">
          <h1 className="text-xl">{t('Cancelled; nothing was moved')}</h1>
          <p className="text-body text-muted-foreground tabular-nums">
            {t('All {n} photos are still in iCloud and in the vault.', {
              n: formatNumber(run.total),
            })}
          </p>
        </div>
      </div>
      <Card
        className={cn('flex flex-wrap gap-2.5 border-0 bg-transparent', !desktop && 'flex-col')}
      >
        <Button variant="primary" size="lg" asChild>
          <Link to={accountPath(run.account.id)}>{t('Back to the account')}</Link>
        </Button>
        <Button variant="ghost" size="lg" onClick={onChooseAgain}>
          {t('Choose photos again')}
        </Button>
      </Card>
    </>
  )
}
