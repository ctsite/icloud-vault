/**
 * The sync history: each run with what it added, updated, found gone from
 * iCloud and failed, and under a run the items that still fail, with retry.
 * Phones get one card per run.
 */
import { Fragment, useId } from 'react'
import { useTranslation } from 'react-i18next'

import { formatPast, runMinutes } from './format'
import { causeLabel, durationText, runResult } from './text'

import { useAccountFailures, useAccountRuns, useRetryFailures } from '@/api/accounts'
import { errorMessage, serverText } from '@/api/errors'
import type { AccountDetail, SyncFailure, SyncRun } from '@/api/types'
import { RetryIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { Pill } from '@/components/ui/status'
import { Table, TableScroll, Td, Th, Tr } from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import { HistoryIcon } from '@/components/icons/icons'
import { formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

/** The items of one run that still fail, with retry for each and for all. */
/** A run's count of photos, and under it the files' part when the run read the drive. */
function RunCount({ photos, files }: { photos: number; files: number | undefined }) {
  const { t } = useTranslation()
  return (
    <>
      {formatNumber(photos)}
      {files !== undefined ? (
        <span className="block text-cap text-muted-foreground">
          {t('Files: {n}', { n: formatNumber(files) })}
        </span>
      ) : null}
    </>
  )
}

/** A failure of the backup of files: the stage `files`, or the server's `files_phase` (reading the drive). */
function isFilesStage(stage: string): boolean {
  return stage === 'files' || stage === 'files_phase'
}

function Failures({
  account,
  failures,
  title,
}: {
  account: AccountDetail
  failures: SyncFailure[]
  title: string
}) {
  const { t } = useTranslation()
  const retry = useRetryFailures(account.id)
  const retryable = failures.filter((f) => f.retryable)
  const send = (ids: string[], name?: string) =>
    retry.mutate(ids, {
      onSuccess: () =>
        toast({
          title: name
            ? t('{name} will be downloaded again.', { name })
            : t('{count} items will be downloaded again.', {
                count: ids.length,
                defaultValue_one: '{count} item will be downloaded again.',
              }),
        }),
    })
  return (
    <div className="flex flex-col rounded-xl border border-border bg-card">
      <div className="flex items-center gap-3 border-b border-border px-3.5 py-2.5">
        <p className="flex-1 text-sm font-semibold">{title}</p>
        {account.canManage && retryable.length > 1 ? (
          <Button
            size="sm"
            disabled={retry.isPending}
            onClick={() => send(retryable.map((f) => f.id))}
          >
            <RetryIcon size={16} />
            {t('Retry all')}
          </Button>
        ) : null}
      </div>
      {failures.some((f) => !f.fileName) ? (
        // An administrator who may not see the photos gets no file names.
        <p className="border-b border-border px-3.5 py-2.5 text-cap text-muted-foreground">
          {t("File names are hidden because you can't see this account's photos.")}
        </p>
      ) : null}
      <ul>
        {failures.map((failure) => (
          <li
            key={failure.id}
            className="flex flex-wrap items-center gap-x-4 gap-y-2 border-b border-border px-3.5 py-2.5 last:border-b-0"
          >
            {failure.fileName ? (
              <span className="flex min-w-0 flex-[1_1_220px] flex-col">
                <span className="mono text-sm break-all">{failure.fileName}</span>
                {isFilesStage(failure.stage) ? (
                  <span className="text-cap text-muted-foreground">{t('iCloud Drive')}</span>
                ) : null}
              </span>
            ) : isFilesStage(failure.stage) ? (
              <span className="min-w-0 flex-[1_1_220px] text-sm text-muted-foreground">
                {t('iCloud Drive')}
              </span>
            ) : (
              <span className="min-w-0 flex-[1_1_220px] text-sm text-muted-foreground">
                {t('File name hidden')}
              </span>
            )}
            <span className="min-w-0 flex-[2_1_260px] text-sm text-muted-foreground">
              {serverText(t, failure.reason.message, failure.reason.args)}
            </span>
            {account.canManage && failure.retryable ? (
              <Button
                variant="ghost"
                size="sm"
                disabled={retry.isPending}
                aria-label={
                  failure.fileName
                    ? t('Retry {name}', { name: failure.fileName })
                    : t('Retry this file')
                }
                onClick={() => send([failure.id], failure.fileName || undefined)}
              >
                {t('Retry')}
              </Button>
            ) : null}
          </li>
        ))}
      </ul>
      {retry.isError ? (
        <Alert tone="err" role="alert" className="m-3">
          <span>{errorMessage(t, retry.error)}</span>
        </Alert>
      ) : null}
    </div>
  )
}

function failedTitle(t: ReturnType<typeof useTranslation>['t'], count: number): string {
  return t('{count} items failed', { count, defaultValue_one: '{count} item failed' })
}

function RunCells({ run }: { run: SyncRun }) {
  const { t } = useTranslation()
  const result = runResult(t, run)
  const minutes = runMinutes(run.startedAt, run.finishedAt)
  return (
    <>
      <Td className="whitespace-nowrap tabular-nums">{formatPast(run.startedAt)}</Td>
      <Td className="whitespace-nowrap">{causeLabel(t, run.cause, run.kind)}</Td>
      <Td>
        <Pill tone={result.tone}>{result.label}</Pill>
      </Td>
      <Td numeric>
        <RunCount photos={run.counts.added} files={run.counts.files?.added} />
      </Td>
      <Td numeric>
        <RunCount photos={run.counts.updated} files={run.counts.files?.updated} />
      </Td>
      <Td numeric>
        <RunCount photos={run.counts.leftIcloud} files={run.counts.files?.leftIcloud} />
      </Td>
      <Td numeric className={cn(run.counts.failed > 0 && 'font-semibold text-st-err')}>
        {formatNumber(run.counts.failed)}
      </Td>
      <Td numeric className="whitespace-nowrap">
        {minutes === null ? '—' : durationText(t, minutes)}
      </Td>
    </>
  )
}

function RunCard({ run }: { run: SyncRun }) {
  const { t } = useTranslation()
  const result = runResult(t, run)
  const minutes = runMinutes(run.startedAt, run.finishedAt)
  return (
    <div className="flex flex-col gap-3 rounded-xl border border-border bg-card p-4">
      <div className="flex items-center gap-3">
        <p className="min-w-0 flex-1 text-sm font-semibold tabular-nums">
          {formatPast(run.startedAt)}
        </p>
        <Pill tone={result.tone}>{result.label}</Pill>
      </div>
      <dl className="grid grid-cols-[minmax(96px,max-content)_minmax(0,1fr)] gap-x-4 gap-y-2 text-[14px] leading-[22px]">
        <dt className="text-muted-foreground">{t('Type', { context: 'run' })}</dt>
        <dd className="m-0">{causeLabel(t, run.cause, run.kind)}</dd>
        <dt className="text-muted-foreground">{t('Added')}</dt>
        <dd className="m-0 tabular-nums">
          <RunCount photos={run.counts.added} files={run.counts.files?.added} />
        </dd>
        <dt className="text-muted-foreground">{t('Updated')}</dt>
        <dd className="m-0 tabular-nums">
          <RunCount photos={run.counts.updated} files={run.counts.files?.updated} />
        </dd>
        <dt className="text-muted-foreground">{t('Now only in the vault')}</dt>
        <dd className="m-0 tabular-nums">
          <RunCount photos={run.counts.leftIcloud} files={run.counts.files?.leftIcloud} />
        </dd>
        <dt className="text-muted-foreground">{t('Failed', { context: 'count' })}</dt>
        <dd
          className={cn('m-0 tabular-nums', run.counts.failed > 0 && 'font-semibold text-st-err')}
        >
          {formatNumber(run.counts.failed)}
        </dd>
        <dt className="text-muted-foreground">{t('Took')}</dt>
        <dd className="m-0 tabular-nums">{minutes === null ? '—' : durationText(t, minutes)}</dd>
      </dl>
      {run.error ? (
        <p className="text-cap text-st-err">{serverText(t, run.error.message, run.error.args)}</p>
      ) : null}
    </div>
  )
}

/**
 * The history, newest first. `limit` shows only the latest runs (the
 * overview) with a way to the full list; without it, pages load on demand.
 */
export function SyncHistory({
  account,
  limit,
  onShowAll,
  hideWhenEmpty = false,
}: {
  account: AccountDetail
  limit?: number
  onShowAll?: () => void
  /** Leave the section out while no sync has run (a summary beside other sections). */
  hideWhenEmpty?: boolean
}) {
  const { t } = useTranslation()
  const id = useId()
  const desktop = useIsDesktop()
  const runs = useAccountRuns(account.id)
  const failures = useAccountFailures(account.id)
  const all = runs.data?.pages.flatMap((page) => page.items) ?? []
  const shown = limit ? all.slice(0, limit) : all
  const open = failures.data?.items ?? []
  const byRun = new Map<string, SyncFailure[]>()
  for (const failure of open) {
    if (!failure.runId || !shown.some((run) => run.id === failure.runId)) continue
    byRun.set(failure.runId, [...(byRun.get(failure.runId) ?? []), failure])
  }
  const elsewhere = open.filter((f) => !f.runId || !byRun.has(f.runId))
  if (hideWhenEmpty && runs.isSuccess && all.length === 0 && open.length === 0) return null

  return (
    <section aria-labelledby={id} className="flex min-w-0 flex-col gap-3">
      <div className="flex min-h-8 items-center">
        <h2 id={id} className="flex-1 text-md">
          {t('Sync history')}
        </h2>
        {onShowAll ? (
          <Button variant="ghost" size="sm" onClick={onShowAll}>
            {t('All runs')}
          </Button>
        ) : null}
      </div>
      {runs.isPending ? (
        <Skeleton className="h-64 rounded-xl" />
      ) : runs.isError ? (
        <ErrorState
          as="h3"
          title={t("The sync history couldn't be loaded")}
          action={
            <Button size="sm" onClick={() => void runs.refetch()}>
              {t('Try again')}
            </Button>
          }
        >
          {errorMessage(t, runs.error)}
        </ErrorState>
      ) : shown.length === 0 ? (
        <EmptyState as="h3" icon={<HistoryIcon />} title={t('No sync has run yet')}>
          {t('Each run is listed here with what it added, updated and could not back up.')}
        </EmptyState>
      ) : desktop ? (
        <TableScroll label={t('Runs')} className="relative rounded-xl border border-border bg-card">
          <Table className="min-w-[680px]">
            <thead>
              <tr>
                <Th>{t('Started')}</Th>
                <Th>{t('Type', { context: 'run' })}</Th>
                <Th>{t('Result')}</Th>
                <Th numeric>{t('Added')}</Th>
                <Th numeric>{t('Updated')}</Th>
                <Th numeric className="break-keep whitespace-normal">
                  {t('Now only in the vault')}
                </Th>
                <Th numeric>{t('Failed', { context: 'count' })}</Th>
                <Th numeric>{t('Took')}</Th>
              </tr>
            </thead>
            <tbody>
              {shown.map((run) => {
                const items = byRun.get(run.id)
                return (
                  <Fragment key={run.id}>
                    <Tr selected={!!items}>
                      <RunCells run={run} />
                    </Tr>
                    {items ? (
                      <tr>
                        <td colSpan={8} className="bg-primary-soft px-4 pb-4">
                          <Failures
                            account={account}
                            failures={items}
                            title={failedTitle(t, items.length)}
                          />
                        </td>
                      </tr>
                    ) : null}
                  </Fragment>
                )
              })}
            </tbody>
          </Table>
        </TableScroll>
      ) : (
        <ul className="flex flex-col gap-2.5" aria-label={t('Sync history')}>
          {shown.map((run) => {
            const items = byRun.get(run.id)
            return (
              <li key={run.id} className="flex flex-col gap-2">
                <RunCard run={run} />
                {items ? (
                  <Failures
                    account={account}
                    failures={items}
                    title={failedTitle(t, items.length)}
                  />
                ) : null}
              </li>
            )
          })}
        </ul>
      )}
      {elsewhere.length > 0 ? (
        <Failures
          account={account}
          failures={elsewhere}
          title={t('{count} items still fail', {
            count: elsewhere.length,
            defaultValue_one: '{count} item still fails',
          })}
        />
      ) : null}
      {!limit && runs.hasNextPage ? (
        <Button
          className="self-center"
          disabled={runs.isFetchingNextPage}
          onClick={() => void runs.fetchNextPage()}
        >
          {t('Show earlier runs')}
        </Button>
      ) : null}
    </section>
  )
}
