/**
 * The vault page's "Space", for everyone: the disks holding the accounts the
 * reader sees, each with its paths, the free space and how long it lasts,
 * and those accounts' use of it. Never the disk's size, what is used on it
 * or other people's accounts (`GET /vault/summary` does not carry them), so
 * no share of the disk can be worked out from it.
 *
 * Each account's bar is scaled to the largest account on the card, so the
 * bars compare across disks. With a single account there is nothing to
 * compare: the bar would always be full and read as a full disk, so there
 * is no bar and no legend.
 */
import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { DiskPaths, EstimateBlock, Legend, TipLine, UseBar } from './parts'
import {
  accountNote,
  accountTotal,
  barLabel,
  diskName,
  forecastEstimate,
  lowDays,
  segments,
  type UseKind,
} from './text'

import { useManagedAccounts } from '@/api/accounts'
import { useAccounts, useCurrentUser, useVaultSummary } from '@/api/queries'
import type { AccountSummary, VaultDisk } from '@/api/types'
import { paths as appPaths } from '@/app/paths'
import { PersonAvatar } from '@/components/ui/avatar'
import { formatBytes, formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

/** Under 30 days the disk is almost full; the share free is not on this page. */
function almostFull(disk: VaultDisk): boolean {
  const days = disk.forecast.days
  return disk.forecast.state === 'estimate' && days !== null && days < lowDays
}

function DiskBlock({
  disk,
  scale,
  bars,
  summaryOf,
  desktop,
  now,
}: {
  disk: VaultDisk
  /** The largest account's use on the card: every bar's whole. */
  scale: number
  bars: boolean
  summaryOf: (id: string) => AccountSummary | undefined
  desktop: boolean
  /** When the page was shown: "today" for a first sync. */
  now: number
}) {
  const { t } = useTranslation()
  const low = almostFull(disk)
  const estimate = forecastEstimate(t, disk.forecast, disk.freeBytes, false)
  // Without an estimate, the big figure is the free space already.
  const freeLine =
    disk.forecast.state === 'estimate'
      ? t('{size} free on this disk', { context: 'available', size: formatBytes(disk.freeBytes) })
      : null
  return (
    <div role="group" aria-label={diskName(t, disk.paths)} className="flex flex-col gap-3.5">
      {desktop ? (
        <div className="flex flex-wrap items-start gap-x-8 gap-y-3.5">
          <div className="flex min-w-0 flex-[1_1_200px] flex-col gap-2">
            <DiskPaths paths={disk.paths} tone={low ? 'warn' : null} />
            {freeLine ? (
              <p className="text-sm text-muted-foreground tabular-nums">{freeLine}</p>
            ) : null}
          </div>
          <EstimateBlock estimate={estimate} align="end" className="ml-auto max-w-[232px]" />
        </div>
      ) : (
        <div className="flex flex-col gap-2.5">
          <DiskPaths paths={disk.paths} tone={low ? 'warn' : null} />
          <EstimateBlock estimate={estimate} align="start" />
          {freeLine ? (
            <p className="text-sm text-muted-foreground tabular-nums">{freeLine}</p>
          ) : null}
        </div>
      )}
      {low ? (
        <TipLine link={{ to: '/trash', label: t('Trash') }}>
          {t('What you can do is empty your own trash. The rest is up to the administrators.')}
        </TipLine>
      ) : null}
      <ul className="m-0 list-none border-t border-border p-0">
        {disk.accounts.map((account) => {
          const total = accountTotal(account)
          const summary = summaryOf(account.id)
          const line = accountNote(t, account, summary?.status === 'disabled', summary, now)
          const parts = segments(
            [
              ['photos', account.photosBytes],
              ['shared', account.sharedAlbumsBytes],
              ['files', account.filesBytes ?? 0],
            ] satisfies [UseKind, number][],
            scale,
          )
          return (
            <li
              key={account.id}
              className="grid grid-cols-[24px_minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 py-3 [&+&]:border-t [&+&]:border-border"
            >
              <PersonAvatar person={summary?.owner ?? null} size="sm" />
              <span className="min-w-0">
                <span className="block font-semibold">{account.name}</span>
                <span className="block text-cap break-keep text-muted-foreground tabular-nums">
                  {line}
                </span>
              </span>
              <span className="self-start pt-0.5 font-semibold tabular-nums">
                {formatBytes(total)}
              </span>
              {bars ? (
                <UseBar
                  parts={parts}
                  label={t('{account}: {parts}', {
                    account: account.name,
                    parts: barLabel(t, parts, null),
                  })}
                  className="col-start-2 col-end-4 h-2"
                />
              ) : null}
            </li>
          )
        })}
      </ul>
    </div>
  )
}

export function VaultSpace() {
  const { t } = useTranslation()
  const id = useId()
  const desktop = useIsDesktop()
  const user = useCurrentUser()
  const admin = user.role === 'admin' || user.role === 'super_admin'
  const disks = useVaultSummary().data?.space?.disks
  const seen = useAccounts().data?.items
  const managed = useManagedAccounts(admin).data?.items
  const [now] = useState(() => Date.now())
  if (!disks || disks.length === 0) return null
  const summaryOf = (accountId: string) =>
    [...(seen ?? []), ...(managed ?? [])].find((a) => a.id === accountId)
  const rows = disks.flatMap((disk) => disk.accounts)
  const bars = new Set(rows.map((row) => row.id)).size > 1
  const scale = Math.max(0, ...rows.map(accountTotal))
  const kinds: UseKind[] = [
    'photos',
    ...(rows.some((row) => row.sharedAlbumsBytes > 0) ? (['shared'] as const) : []),
    ...(rows.some((row) => (row.filesBytes ?? 0) > 0) ? (['files'] as const) : []),
  ]
  const sub =
    disks.length > 1
      ? t('Accounts you can see, on {n} disks', {
          count: disks.length,
          n: formatNumber(disks.length),
        })
      : t('Accounts you can see')
  const edge = desktop ? '-mx-[18px] px-[18px]' : '-mx-4 px-4'
  return (
    <section aria-labelledby={id} className="flex min-w-0 flex-col gap-3">
      <div className="flex min-h-8 flex-wrap items-baseline gap-x-3 gap-y-0.5 px-1">
        <h2 id={id} className={desktop ? 'text-lg' : 'text-sm font-semibold text-muted-foreground'}>
          {t('Space')}
        </h2>
        <span className={cn('text-muted-foreground', desktop ? 'text-sm' : 'text-cap')}>{sub}</span>
      </div>
      <div
        className={cn(
          'flex flex-col overflow-hidden rounded-2xl border border-border bg-card',
          desktop ? 'gap-3.5 p-[18px]' : 'gap-3.5 p-4',
        )}
      >
        {disks.map((disk, index) => (
          <div
            key={disk.paths.join('\n') || `disk-${index}`}
            className={cn(index > 0 && ['mt-1 border-t border-border pt-[18px]', edge])}
          >
            <DiskBlock
              disk={disk}
              scale={scale}
              bars={bars}
              summaryOf={summaryOf}
              desktop={desktop}
              now={now}
            />
          </div>
        ))}
        {bars ? (
          <div className={cn(disks.length > 1 && ['mt-1 border-t border-border pt-4', edge])}>
            <Legend items={kinds.map((kind) => ({ kind }))} />
          </div>
        ) : null}
        <TipLine
          muted
          link={
            admin ? { to: appPaths.overviewStorage, label: t('All disks (administrators)') } : null
          }
        >
          {t(
            "Only the accounts you can see are listed; how much other people's accounts use is not shown here.",
          )}
        </TipLine>
      </div>
    </section>
  )
}
