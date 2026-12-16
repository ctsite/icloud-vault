/**
 * The vault page's "Backup health": one conclusion for every account the
 * reader sees (administrators: every account, figures only), then a row per
 * account with its dot and sentence and when it was last fully verified,
 * each leading to the account's overview.
 */
import type { TFunction } from 'i18next'
import { useId } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { HealthIcon, HealthState } from './parts'
import { healthDetail, lastFullLine, turnedOff } from './text'

import { useManagedAccounts } from '@/api/accounts'
import { useAccounts, useCurrentUser, useVaultSummary } from '@/api/queries'
import type { AccountBackupHealth, UserSummary } from '@/api/types'
import { paths } from '@/app/paths'
import { ChevronRightIcon } from '@/components/icons/icons'
import { PersonAvatar } from '@/components/ui/avatar'
import { formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

/** The conclusion over every account: files no longer retrievable, or none found. */
function conclusion(t: TFunction, rows: readonly AccountBackupHealth[]) {
  const lost = rows.filter((row) => row.health.state === 'lost')
  const first = lost[0]
  if (first) {
    const title = t('{n} accounts have files that can no longer be retrieved from iCloud', {
      count: lost.length,
      n: formatNumber(lost.length),
      defaultValue_one: '{n} account has files that can no longer be retrieved from iCloud',
    })
    if (rows.length === lost.length) {
      return { lost: true, title, sub: healthDetail(t, first.health, null) }
    }
    const sub =
      lost.length === 1
        ? t('{account} has {n}. Everything verified in the other accounts is fine.', {
            account: first.name,
            n: formatNumber(first.health.unrecoverable),
          })
        : t('Everything verified in the other accounts is fine.')
    return { lost: true, title, sub }
  }
  const only = rows.length === 1 ? rows[0] : undefined
  const sub =
    only?.health.state === 'first_sync'
      ? t('The files downloaded so far are here and match what was downloaded.')
      : t('In all {n} accounts, every verified file is here and matches what was downloaded.', {
          count: rows.length,
          n: formatNumber(rows.length),
          defaultValue_one: 'Every verified file is here and matches what was downloaded.',
        })
  return { lost: false, title: t('No problems found'), sub }
}

function Row({
  row,
  owner,
  desktop,
}: {
  row: AccountBackupHealth
  owner: UserSummary | null
  desktop: boolean
}) {
  const { t, i18n } = useTranslation()
  const when = lastFullLine(t, row.health, turnedOff(row.health, row.status), i18n.language)
  return (
    <Link
      to={paths.account(row.id)}
      className={cn(
        'flex items-center gap-3 bg-card py-2 pr-3 pl-[18px] hover:bg-muted [&+&]:border-t [&+&]:border-border',
        desktop ? 'min-h-[60px]' : 'min-h-16 pl-4',
      )}
    >
      <PersonAvatar person={owner} />
      <span className="flex min-w-0 flex-1 flex-col">
        <span className="font-semibold">{row.name}</span>
        <HealthState health={row.health} className="text-sm" />
        {desktop ? null : (
          <span className="text-cap text-muted-foreground tabular-nums">{when}</span>
        )}
      </span>
      {desktop ? (
        <span className="shrink-0 text-right text-cap text-muted-foreground tabular-nums">
          {when}
        </span>
      ) : null}
      <ChevronRightIcon size={18} className="shrink-0 text-faint-foreground" />
    </Link>
  )
}

export function VaultHealth() {
  const { t } = useTranslation()
  const id = useId()
  const desktop = useIsDesktop()
  const user = useCurrentUser()
  const admin = user.role === 'admin' || user.role === 'super_admin'
  const rows = useVaultSummary().data?.backupHealth
  const seen = useAccounts().data?.items
  const managed = useManagedAccounts(admin).data?.items
  if (!rows || rows.length === 0) return null
  const ownerOf = (accountId: string) =>
    [...(seen ?? []), ...(managed ?? [])].find((a) => a.id === accountId)?.owner ?? null
  const head = conclusion(t, rows)
  return (
    <section aria-labelledby={id} className="flex min-w-0 flex-col gap-3">
      <div className="flex min-h-8 flex-wrap items-baseline gap-x-3 gap-y-0.5 px-1">
        <h2 id={id} className={desktop ? 'text-lg' : 'text-sm font-semibold text-muted-foreground'}>
          {t('Backup health')}
        </h2>
        {desktop ? (
          <span className="text-sm text-muted-foreground">
            {t('Whether files are still there and intact')}
          </span>
        ) : null}
      </div>
      <div className="overflow-hidden rounded-2xl border border-border bg-card">
        <div className="flex items-center gap-3.5 px-[18px] py-4 max-md:px-4 max-md:py-3.5">
          <HealthIcon state={head.lost ? 'lost' : 'ok'} />
          <div className="flex min-w-0 flex-1 flex-col">
            <p className="text-md tabular-nums">{head.title}</p>
            <p className="text-sm text-muted-foreground tabular-nums">{head.sub}</p>
          </div>
        </div>
        <div className={cn('flex flex-col', !desktop && 'border-t border-border')}>
          {rows.map((row) => (
            <Row key={row.id} row={row} owner={ownerOf(row.id)} desktop={desktop} />
          ))}
        </div>
      </div>
    </section>
  )
}
