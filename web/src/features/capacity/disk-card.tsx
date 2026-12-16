/**
 * A disk on the administration overview: its paths, how full it is and how
 * long it lasts at the recent pace, a bar of what takes the space, what can
 * be done when it is almost full, and each account's use of it.
 *
 * Desktops put the estimate on the right of the paths; phones stack
 * everything in one column (paths, estimate, size, bar, legend as a small
 * table, the tip, the accounts in two lines each).
 */
import { useId, useState } from 'react'
import { Trans, useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { DiskPaths, EstimateBlock, Legend, Sparkline, TipLine, UseBar } from './parts'
import {
  accountNote,
  accountTotal,
  barLabel,
  diskEstimate,
  diskLine,
  diskName,
  diskParts,
  growthText,
  segments,
  whatYouCanDo,
} from './text'

import type { AccountSummary, StorageDisk, StorageDiskAccount } from '@/api/types'
import { paths as appPaths } from '@/app/paths'
import { ChevronDownIcon } from '@/components/icons/icons'
import { PersonAvatar } from '@/components/ui/avatar'
import { Card } from '@/components/ui/card'
import { formatBytes } from '@/lib/format'
import { cn } from '@/lib/utils'

function AccountRow({
  row,
  summary,
  desktop,
  now,
}: {
  row: StorageDiskAccount
  summary: AccountSummary | undefined
  desktop: boolean
  /** When the page was shown: "today" for a first sync. */
  now: number
}) {
  const { t } = useTranslation()
  const note = accountNote(t, row, row.disabled || summary?.status === 'disabled', summary, now)
  const growth = growthText(t, row.growthBytes)
  const sum = (
    <span className={cn('text-right tabular-nums', !desktop && 'row-span-2 self-start')}>
      <span className="block font-semibold">{formatBytes(accountTotal(row))}</span>
      <span className="block text-cap text-muted-foreground">{growth}</span>
    </span>
  )
  const spark = (
    <Sparkline
      values={row.growth}
      width={desktop ? 132 : 88}
      height={desktop ? 28 : 24}
      label={t('{account}, last 30 days: {growth}', { account: row.name, growth })}
    />
  )
  // The press area reaches 44 px high around the name (the row is lower on phones).
  const name = (
    <Link
      to={appPaths.account(row.id)}
      className="relative block min-w-0 font-semibold after:absolute after:inset-x-0 after:top-1/2 after:h-11 after:-translate-y-1/2 hover:underline"
    >
      <span className="block truncate">{row.name}</span>
    </Link>
  )
  if (desktop) {
    return (
      <li className="grid min-h-12 grid-cols-[24px_minmax(120px,1.2fr)_minmax(0,1.6fr)_132px_minmax(72px,auto)] items-center gap-x-3.5 text-sm [&+&]:border-t [&+&]:border-border">
        <PersonAvatar person={summary?.owner ?? null} size="sm" />
        {name}
        <span className="truncate text-muted-foreground tabular-nums">{note}</span>
        {spark}
        {sum}
      </li>
    )
  }
  return (
    <li className="grid grid-cols-[24px_minmax(0,1fr)_88px_auto] items-center gap-x-2.5 gap-y-0.5 py-2.5 text-sm [&+&]:border-t [&+&]:border-border">
      <PersonAvatar person={summary?.owner ?? null} size="sm" />
      {name}
      {spark}
      {sum}
      <span className="col-start-2 col-end-4 text-cap break-keep text-muted-foreground tabular-nums">
        {note}
      </span>
    </li>
  )
}

export function DiskCard({
  disk,
  accounts,
  desktop,
}: {
  disk: StorageDisk
  /** The managed accounts, for their owners' avatars and first syncs. */
  accounts: readonly AccountSummary[]
  desktop: boolean
}) {
  const { t } = useTranslation()
  const listId = useId()
  const [open, setOpen] = useState(false)
  const [now] = useState(() => Date.now())
  const paths = disk.paths.map((p) => p.path)
  const estimate = diskEstimate(t, disk)
  const parts = segments(diskParts(disk), disk.totalBytes)
  const tone = disk.state === 'full' ? 'err' : estimate.tone
  // Only the accounts with folders here; one whose thumbnails alone are here counts with the disk's.
  const rows = disk.accounts.filter((a) => accountTotal(a) > 0)
  const full = disk.fullAccounts
  const fullFirst = full[0]
  const tip =
    disk.state === 'full'
      ? fullFirst && full.length === 1
        ? {
            text: t(
              'Free up space or move the account folder of {account} somewhere else, then retry.',
              { account: fullFirst.name },
            ),
            link: { to: appPaths.account(fullFirst.id), label: t('View account') },
          }
        : {
            text: t(
              'Free up space or move the account folders of these accounts somewhere else, then retry.',
            ),
            link: { to: appPaths.accounts, label: t('iCloud accounts') },
          }
      : disk.forecast.state === 'no_growth' && tone === null
        ? {
            text: t(
              'Over these 30 days no more was added than was cleared, so there is no estimate of how long the disk lasts. Once usage grows again, the estimate comes back here.',
            ),
            link: null,
          }
        : (() => {
            const todo = whatYouCanDo(t, disk)
            return todo
              ? {
                  text: todo,
                  link: disk.trashBytes > 0 ? { to: '/trash', label: t('Trash') } : null,
                }
              : null
          })()
  const legend = [
    ...parts.map((part) => ({ kind: part.kind, bytes: part.bytes })),
    { kind: 'free' as const, bytes: disk.freeBytes },
  ]
  const summaryOf = (id: string) => accounts.find((a) => a.id === id)
  const count = t('{count} accounts', {
    count: rows.length,
    defaultValue_one: '{count} account',
  })
  return (
    <Card
      role="group"
      aria-label={diskName(t, paths)}
      className={cn('flex flex-col', desktop ? 'gap-4 p-5' : 'gap-3.5 p-4')}
    >
      {desktop ? (
        <div className="flex flex-wrap items-start gap-x-8 gap-y-3.5">
          <div className="flex min-w-0 flex-[1_1_380px] flex-col gap-2.5">
            <DiskPaths paths={paths} tone={tone} />
            <p className="text-sm text-muted-foreground tabular-nums">{diskLine(t, disk)}</p>
          </div>
          <EstimateBlock estimate={estimate} align="end" className="ml-auto" />
        </div>
      ) : (
        <div className="flex flex-col gap-2.5">
          <DiskPaths paths={paths} tone={tone} />
          <EstimateBlock estimate={estimate} align="start" />
          <p className="text-sm text-muted-foreground tabular-nums">{diskLine(t, disk)}</p>
        </div>
      )}
      <UseBar parts={parts} label={barLabel(t, parts, disk.freeBytes)} className="h-3.5" />
      <Legend items={legend} table={!desktop} />
      {tip ? <TipLine link={tip.link}>{tip.text}</TipLine> : null}
      {rows.length > 0 ? (
        <div className="-mb-3 flex flex-col">
          <button
            type="button"
            aria-expanded={open}
            aria-controls={listId}
            onClick={() => setOpen((value) => !value)}
            className={cn(
              '-mt-1 flex min-h-11 w-full items-center gap-2 border-t border-border text-left text-sm font-semibold',
              !desktop && 'whitespace-nowrap',
            )}
          >
            {t('Usage by account')}
            <span className="min-w-0 text-sm font-normal whitespace-normal text-muted-foreground tabular-nums">
              {open ? t('{accounts}; the lines show the last 30 days', { accounts: count }) : count}
            </span>
            <ChevronDownIcon
              size={18}
              className={cn(
                'ml-auto flex-none text-muted-foreground transition-transform',
                open && 'rotate-180',
              )}
            />
          </button>
          <ul id={listId} hidden={!open} className="m-0 mb-3 list-none p-0">
            {rows.map((row) => (
              <AccountRow
                key={row.id}
                row={row}
                summary={summaryOf(row.id)}
                desktop={desktop}
                now={now}
              />
            ))}
          </ul>
        </div>
      ) : null}
    </Card>
  )
}

/** A root whose disk the server cannot read: no bar, no estimate. */
export function UnreadableDisk({ path, usedBytes }: { path: string; usedBytes: number }) {
  const { t } = useTranslation()
  return (
    <Card
      role="group"
      aria-label={diskName(t, [path])}
      className="flex flex-wrap items-center gap-x-4 gap-y-2 p-5 max-md:p-4"
    >
      <DiskPaths paths={[path]} tone={null} />
      <Trans
        i18nKey="<big>{used}</big> used; the disk's free space can't be read"
        values={{ used: formatBytes(usedBytes) }}
        components={{ big: <span className="font-semibold text-foreground tabular-nums" /> }}
        parent="p"
        className="text-sm text-muted-foreground"
      />
    </Card>
  )
}
