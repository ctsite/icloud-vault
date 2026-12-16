/**
 * Freeing iCloud storage, first step: a row summing up the chosen account's
 * backup health, leading to its overview. It never stops the next step: the
 * three confirmations that follow are what guard each photo.
 */
import type { TFunction } from 'i18next'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { daysAgo } from './text'

import type { BackupHealth } from '@/api/types'
import { paths } from '@/app/paths'
import {
  ChevronRightIcon,
  HealthCheckingIcon,
  HealthLostIcon,
  HealthOkIcon,
} from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { formatNumber } from '@/lib/format'
import { cn } from '@/lib/utils'

function desktopTitle(t: TFunction, health: BackupHealth, account: string, when: string | null) {
  const n = formatNumber(health.unrecoverable)
  switch (health.state) {
    case 'lost':
      return t('Backup health of {account}: {n} files can no longer be retrieved from iCloud', {
        account,
        count: health.unrecoverable,
        n,
        defaultValue_one:
          'Backup health of {account}: {n} file can no longer be retrieved from iCloud',
      })
    case 'ok':
      return when
        ? t('Backup health of {account}: everything verified, last full verification {when}', {
            account,
            when,
          })
        : t('Backup health of {account}: everything verified', { account })
    case 'checking':
      return t('Backup health of {account}: some still being verified', { account })
    case 'first_sync':
      return t('Backup health of {account}: first sync; downloads verified', { account })
    case 'disabled':
      return t('Backup health of {account}: turned off, not verified', { account })
  }
}

function phoneTitle(t: TFunction, health: BackupHealth) {
  switch (health.state) {
    case 'lost':
      return t('Backup health: {n} files can no longer be retrieved from iCloud', {
        count: health.unrecoverable,
        n: formatNumber(health.unrecoverable),
        defaultValue_one: 'Backup health: {n} file can no longer be retrieved from iCloud',
      })
    case 'ok':
      return t('Backup health: everything verified')
    case 'checking':
      return t('Backup health: some still being verified')
    case 'first_sync':
      return t('Backup health: first sync; downloads verified')
    case 'disabled':
      return t('Backup health: turned off, not verified')
  }
}

export function FreeSpaceHealth({
  health,
  accountId,
  accountName,
  phone = false,
}: {
  health: BackupHealth
  accountId: string
  accountName: string
  phone?: boolean
}) {
  const { t, i18n } = useTranslation()
  const lost = health.state === 'lost'
  const when =
    health.fullyConfirmedAt && health.state !== 'disabled'
      ? daysAgo(health.fullyConfirmedAt, i18n.language)
      : null
  const summary = t(
    'This sums up the whole account. It does not replace the three confirmations that follow.',
  )
  const warning = t(
    'Some files in the vault went missing or were damaged. Once photos leave iCloud, the copy in the vault is the only one, so look into the cause before you go on.',
  )
  const icon = lost ? (
    <HealthLostIcon size={18} className="shrink-0 text-st-warn" />
  ) : health.state === 'ok' ? (
    <HealthOkIcon size={18} className="shrink-0 text-st-ok" />
  ) : (
    <HealthCheckingIcon size={18} className="shrink-0 text-muted-foreground" />
  )
  const tone = lost ? 'bg-st-warn-bg' : 'bg-muted'
  const to = paths.account(accountId)

  if (phone) {
    const sub = lost
      ? warning
      : when && health.state === 'ok'
        ? t(
            'Last full verification {when}. This sums up the whole account. It does not replace the three confirmations that follow.',
            { when },
          )
        : summary
    return (
      <Link
        to={to}
        className={cn(
          'flex min-h-14 items-center gap-2.5 rounded-[14px] py-2.5 pr-2.5 pl-3.5 text-[14px] leading-[22px]',
          tone,
        )}
      >
        {icon}
        <span className="flex min-w-0 flex-1 flex-col">
          <span className="font-semibold tabular-nums">{phoneTitle(t, health)}</span>
          <span className="text-sm text-muted-foreground tabular-nums">{sub}</span>
        </span>
        <span className="sr-only">{t('Account overview')}</span>
        <ChevronRightIcon size={18} className="shrink-0 text-muted-foreground" />
      </Link>
    )
  }

  return (
    <div
      role="note"
      aria-label={t('Backup health of this account')}
      className={cn(
        'flex flex-wrap items-center gap-x-3 gap-y-2 rounded-[14px] py-2.5 pr-2.5 pl-4 text-[14px] leading-[22px]',
        tone,
      )}
    >
      {icon}
      <p className="min-w-0 flex-[1_1_320px]">
        <span className="font-semibold tabular-nums">
          {desktopTitle(t, health, accountName, when)}
        </span>
        <span className="block text-sm text-muted-foreground">
          {lost
            ? t(
                'Some files in the vault went missing or were damaged. Once photos leave iCloud, the copy in the vault is the only one, so look into the cause before you go on. The three confirmations that follow stay the same.',
              )
            : summary}
        </span>
      </p>
      <Button asChild variant="ghost" size="sm">
        <Link to={to}>
          {t('Account overview')}
          <ChevronRightIcon size={16} />
        </Link>
      </Button>
    </div>
  )
}
