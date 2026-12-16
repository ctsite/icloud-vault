import { useQueryClient } from '@tanstack/react-query'
import { useCallback, useEffect, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, Navigate } from 'react-router'

import { UpgradeConfirm } from './upgrade-confirm'
import {
  bytesOfTotal,
  formatDuration,
  localLogLine,
  secondsBetween,
  shownStep,
  stepIndex,
  upgradeStatus,
} from './upgrade-logic'

import { useServerEvent } from '@/api/events'
import { errorMessage, isApiError, serverText } from '@/api/errors'
import { queryKeys } from '@/api/queries'
import { refresh } from '@/api/refresh'
import { systemKeys } from '@/api/system'
import { updateKeys, useUpdateStatus, useUpgrade, useUpgradeLog } from '@/api/updates'
import type { Upgrade } from '@/api/types'
import { CheckIcon, DownloadIcon, RetryIcon } from '@/components/icons/icons'
import { ProductMark } from '@/components/icons/product-mark'
import { usePageTitle } from '@/components/shell/page-title'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { ErrorState, Skeleton } from '@/components/ui/states'
import { Dot } from '@/components/ui/status'
import { StepList } from '@/components/ui/stepper'
import { joinNames } from '@/i18n/labels'
import { productName } from '@/i18n'
import { downloadText } from '@/lib/clipboard'
import { formatBytes, formatTime } from '@/lib/format'
import { TwoSentences } from '@/features/admin/system/two-sentences'
import { paths } from '@/app/paths'

/** The time now, updated every second while `live`. */
function useNow(live: boolean): number {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    if (!live) return undefined
    const timer = window.setInterval(() => setNow(Date.now()), 1000)
    return () => window.clearInterval(timer)
  }, [live])
  return now
}

/** The page without the navigation: the mark at the top, one column. */
function FullPage({ home, children }: { home: boolean; children: ReactNode }) {
  const mark = (
    <>
      <ProductMark size={28} />
      <span>{productName}</span>
    </>
  )
  const markClass =
    'flex items-center gap-2.5 text-[16px] font-semibold tracking-[-0.005em] whitespace-nowrap'
  return (
    <div className="flex min-h-dvh flex-col items-center px-4">
      <header className="flex w-full max-w-[1120px] items-center py-5">
        {home ? (
          <Link to={paths.settings} className={markClass}>
            {mark}
          </Link>
        ) : (
          <span className={markClass}>{mark}</span>
        )}
      </header>
      <main
        id="main"
        tabIndex={-1}
        className="flex w-full max-w-[600px] flex-col gap-7 pt-4 pb-14 md:pt-8"
      >
        {children}
      </main>
    </div>
  )
}

function Running({
  upgrade,
  away,
  awaySince,
}: {
  upgrade: Upgrade
  away: boolean
  awaySince: number | null
}) {
  const { t, i18n } = useTranslation()
  const now = useNow(true)
  const shown = shownStep(upgrade.step, away)
  const status = upgradeStatus(upgrade.step, away)
  usePageTitle(t('Upgrading to {version}', { version: upgrade.to }))
  const { download, backup } = upgrade
  const waitingSince =
    upgrade.step === 'start' ? Date.parse(upgrade.stepStartedAt) : (awaySince ?? now)
  const statusText = (() => {
    switch (status) {
      case 'downloading':
        return t('Downloading the new version; the website still works')
      case 'backing_up':
        return t('Backing up the database; the website still works')
      case 'restarting':
        return t('Restarting; this page comes back by itself when done')
      case 'checking':
        return t('Checking that the new version works')
    }
  })()
  const restartNote = stepIndex(shown) >= stepIndex('stop') || away
  const started = formatTime(upgrade.startedAt)
  const footnote = upgrade.startedBy
    ? upgrade.runner === 'docker_socket'
      ? t('{from} → {to}, run by a short-lived helper container, started at {time} by {name}', {
          from: upgrade.from,
          to: upgrade.to,
          time: started,
          name: upgrade.startedBy.displayName,
        })
      : t('{from} → {to}, run by the management package on QTS, started at {time} by {name}', {
          from: upgrade.from,
          to: upgrade.to,
          time: started,
          name: upgrade.startedBy.displayName,
        })
    : upgrade.runner === 'docker_socket'
      ? t('{from} → {to}, run by a short-lived helper container, started at {time}', {
          from: upgrade.from,
          to: upgrade.to,
          time: started,
        })
      : t('{from} → {to}, run by the management package on QTS, started at {time}', {
          from: upgrade.from,
          to: upgrade.to,
          time: started,
        })
  return (
    <>
      <div className="flex flex-col items-start gap-5">
        <ProductMark busy size={88} label={t('Upgrading')} />
        <div className="flex flex-col gap-2">
          <h1 className="text-display">{t('Upgrading to {version}', { version: upgrade.to })}</h1>
          <p role="status" aria-live="polite" className="flex items-center gap-2.5 text-body">
            <Dot className="bg-primary" aria-hidden="true" />
            {statusText}
          </p>
        </div>
      </div>
      <StepList
        label={t('Upgrade steps')}
        current={stepIndex(shown)}
        steps={[
          {
            label: t('Download the new version'),
            detail:
              download.seconds !== null
                ? t('{size}, took {duration}', {
                    size: formatBytes(download.totalBytes),
                    duration: formatDuration(t, download.seconds),
                  })
                : shown !== 'download'
                  ? formatBytes(download.totalBytes)
                  : t('{progress}, the website still works', {
                      progress: bytesOfTotal(
                        download.doneBytes,
                        download.totalBytes,
                        i18n.language,
                      ),
                    }),
            progress:
              shown === 'download' && download.totalBytes > 0
                ? (download.doneBytes / download.totalBytes) * 100
                : undefined,
          },
          {
            label: t('Back up the database'),
            detail: backup
              ? t('Saved as {file} ({size})', {
                  file: backup.fileName,
                  size: formatBytes(backup.sizeBytes),
                })
              : undefined,
          },
          {
            label: t('Stop the service'),
            detail:
              upgrade.pausedAccounts.length > 0
                ? t('Syncing stopped at a safe point and continues after the upgrade')
                : t('No sync was running'),
          },
          {
            label: t('Start the new version'),
            detail:
              shown === 'start'
                ? t('Waiting for the new version to answer, {duration} so far', {
                    duration: formatDuration(t, secondsBetween(waitingSince, now)),
                  })
                : undefined,
          },
          { label: t('Check that it works') },
        ]}
      />
      <Alert tone="neutral">
        <p className="text-sm">
          {restartNote
            ? t(
                "It's normal that the website can't be reached now: the service is switching to the new version. This page tries to connect every 3 seconds and shows the result once it's back. You can also close it; you'll see the result the next time you open the website.",
              )
            : t(
                "You can close this page; the upgrade goes on in the background. The service restarts only when the download is done, and then the website can't be reached for about 1 minute.",
              )}
        </p>
      </Alert>
      <p className="text-cap text-muted-foreground tabular-nums">{footnote}</p>
    </>
  )
}

function LogDialog({
  open,
  onOpenChange,
  upgrade,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  upgrade: Upgrade
}) {
  const { t } = useTranslation()
  const log = useUpgradeLog(open)
  const lines = log.data?.lines ?? []
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={onOpenChange}
      title={t('Upgrade log')}
      description={t('{from} → {to}, as the service wrote it.', {
        from: upgrade.from,
        to: upgrade.to,
      })}
      className="md:max-w-[640px]"
      footer={
        <>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {t('Close')}
          </Button>
          <Button
            disabled={lines.length === 0}
            onClick={() =>
              downloadText(`icloud-vault-upgrade-${upgrade.to}.log`, `${lines.join('\n')}\n`)
            }
          >
            <DownloadIcon />
            {t('Download')}
          </Button>
        </>
      }
    >
      {log.isPending ? (
        <Skeleton className="h-48 rounded-lg" />
      ) : log.isError ? (
        <p role="alert" className="text-sm text-st-err">
          {errorMessage(t, log.error)}
        </p>
      ) : (
        <pre
          lang="en"
          className="m-0 max-h-[50dvh] overflow-auto rounded-lg bg-muted px-3.5 py-3 mono text-[12.5px] leading-5 whitespace-pre-wrap"
        >
          {lines.map((line) => localLogLine(line)).join('\n')}
        </pre>
      )}
    </ResponsiveDialog>
  )
}

function Succeeded({ upgrade }: { upgrade: Upgrade }) {
  const { t, i18n } = useTranslation()
  usePageTitle(t('Upgraded to {version}', { version: upgrade.to }))
  const took = upgrade.finishedAt ? secondsBetween(upgrade.startedAt, upgrade.finishedAt) : 0
  const resumed = upgrade.pausedAccounts.map((a) => a.name)
  const restarted = t('The service restarted at {time}, and the whole upgrade took {duration}.', {
    time: formatTime(upgrade.restartedAt ?? upgrade.finishedAt ?? upgrade.startedAt),
    duration: formatDuration(t, took),
  })
  return (
    <>
      <div className="flex flex-col gap-5">
        <span className="grid size-[88px] place-items-center rounded-[27px] bg-st-ok-bg text-st-ok">
          <CheckIcon size={40} strokeWidth={2} />
        </span>
        <div role="status" className="flex flex-col gap-2">
          <h1 className="text-display">{t('Upgraded to {version}', { version: upgrade.to })}</h1>
          <p className="text-body text-muted-foreground tabular-nums">
            {resumed.length > 0 ? (
              <TwoSentences
                first={restarted}
                second={t('Syncing of {accounts} has picked up again.', {
                  accounts: joinNames(i18n.language, resumed),
                })}
              />
            ) : (
              restarted
            )}
          </p>
        </div>
      </div>
      {upgrade.newFeatures.length > 0 ? (
        <Card className="flex flex-col gap-3 px-6 py-5">
          <section aria-labelledby="upgrade-new" className="flex flex-col gap-3">
            <h2 id="upgrade-new" className="text-md">
              {t('New features you can use now')}
            </h2>
            {/* Release notes come from GitHub, in English. */}
            <ul lang="en" className="m-0 flex list-disc flex-col gap-1.5 pl-5 text-sm">
              {upgrade.newFeatures.map((item) => (
                <li key={item}>{item}</li>
              ))}
            </ul>
            <Link
              to={paths.about}
              className="text-sm text-primary underline underline-offset-[3px]"
            >
              {t("See everything that's new")}
            </Link>
          </section>
        </Card>
      ) : null}
      <div className="flex gap-2.5">
        <Button variant="primary" size="lg" asChild>
          <Link to={paths.settings}>{t('Back to overview')}</Link>
        </Button>
      </div>
    </>
  )
}

function RolledBack({ upgrade }: { upgrade: Upgrade }) {
  const { t } = useTranslation()
  usePageTitle(t("The upgrade didn't finish"))
  const status = useUpdateStatus()
  const [confirming, setConfirming] = useState(false)
  const [log, setLog] = useState(false)
  const failure = upgrade.failure
  const offer = status.data?.available
  return (
    <>
      <div className="flex flex-col gap-5">
        <span className="grid size-[88px] place-items-center rounded-[27px] bg-st-err-bg text-st-err">
          <RetryIcon size={40} strokeWidth={2} />
        </span>
        <div role="alert" className="flex flex-col gap-2">
          <h1 className="text-display">
            {upgrade.restartedAt === null
              ? // It stopped before the service did: nothing was switched.
                t("The upgrade didn't finish; {version} kept running", { version: upgrade.from })
              : t("The upgrade didn't finish; switched back to {version}", {
                  version: upgrade.from,
                })}
          </h1>
          {failure ? (
            <p className="text-body">
              {serverText(t, failure.summary.message, failure.summary.args)}
            </p>
          ) : null}
        </div>
      </div>
      {failure ? (
        <Card className="flex flex-col gap-3 px-6 py-5">
          <section aria-labelledby="upgrade-why" className="flex flex-col gap-3">
            <h2 id="upgrade-why" className="text-md">
              {t('What happened')}
            </h2>
            <p className="text-sm">{serverText(t, failure.reason.message, failure.reason.args)}</p>
            <details>
              <summary className="flex min-h-8 cursor-pointer items-center text-sm text-primary">
                {t('Details')}
              </summary>
              <pre
                lang="en"
                className="m-0 mt-2 overflow-x-auto rounded-lg bg-muted px-3.5 py-3 mono text-[12.5px] leading-5 whitespace-pre-wrap"
              >
                {failure.log.map((line) => localLogLine(line)).join('\n')}
              </pre>
            </details>
          </section>
        </Card>
      ) : null}
      <div className="flex flex-wrap gap-2.5">
        <Button
          variant="primary"
          size="lg"
          disabled={!offer || !status.data?.install.canUpgrade}
          onClick={() => setConfirming(true)}
        >
          {t('Try again')}
        </Button>
        <Button size="lg" onClick={() => setLog(true)}>
          {t('View log')}
        </Button>
        <Button variant="ghost" size="lg" asChild>
          <Link to={paths.settings}>{t('Back to overview')}</Link>
        </Button>
      </div>
      {offer && status.data ? (
        <UpgradeConfirm
          open={confirming}
          onOpenChange={setConfirming}
          version={offer.version}
          current={status.data.current.version}
          mode={status.data.install.mode}
        />
      ) : null}
      <LogDialog open={log} onOpenChange={setLog} upgrade={upgrade} />
    </>
  )
}

/**
 * The upgrade, a full page without the navigation (administrators): its
 * steps while it runs, then how it ended. While the server restarts every
 * request fails; the page keeps asking every 3 seconds and shows that as
 * expected, then the result.
 */
export function Component() {
  const { t } = useTranslation()
  const client = useQueryClient()
  const query = useUpgrade()
  const upgrade = query.data?.upgrade ?? null
  const away = query.isError && isApiError(query.error) && query.error.status === 0
  // The server last answered: while it is away, the new version is starting since about then.
  const awaySince = away ? query.dataUpdatedAt : null
  const state = upgrade?.state

  // When it ends, everything that shows the version or the reminders is out of date.
  useEffect(() => {
    if (!state || state === 'running') return
    void client.invalidateQueries({ queryKey: updateKeys.status })
    void client.invalidateQueries({ queryKey: queryKeys.attention })
    void client.invalidateQueries({ queryKey: systemKeys.instance })
  }, [client, state])

  useServerEvent(
    'updates.changed',
    useCallback(() => refresh(client, updateKeys.upgrade), [client]),
  )

  if (query.isPending) {
    return (
      <FullPage home={false}>
        <Skeleton className="h-[480px] rounded-xl" />
      </FullPage>
    )
  }
  if (!upgrade) {
    if (query.isError) {
      return (
        <FullPage home>
          <ErrorState
            as="h1"
            title={t("Can't reach Vault for iCloud")}
            details={errorMessage(t, query.error)}
          >
            {t('This page tries again every 3 seconds.')}
          </ErrorState>
        </FullPage>
      )
    }
    return <Navigate to={paths.about} replace />
  }
  return (
    <FullPage home={upgrade.state !== 'running'}>
      {upgrade.state === 'running' ? (
        <Running upgrade={upgrade} away={away} awaySince={awaySince} />
      ) : upgrade.state === 'succeeded' ? (
        <Succeeded upgrade={upgrade} />
      ) : (
        <RolledBack upgrade={upgrade} />
      )}
    </FullPage>
  )
}
