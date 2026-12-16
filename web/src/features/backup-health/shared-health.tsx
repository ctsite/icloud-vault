/**
 * The shared albums' backup health, a line under their figures on the
 * account's Photos tab: their files are counted only here, never in the
 * overview's card.
 */
import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { daysAgo, healthDetail, healthPause } from './text'
import { UnrecoverableDialog } from './unrecoverable-dialog'

import type { AccountDetail } from '@/api/types'
import { HealthCheckingIcon, HealthLostIcon, HealthOkIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { formatNumber } from '@/lib/format'

export function SharedHealthLine({ account }: { account: AccountDetail }) {
  const { t, i18n } = useTranslation()
  const [open, setOpen] = useState(false)
  const health = account.sharedAlbums.health
  if (health.files === 0 && !open) return null
  const pause =
    account.status === 'disabled' ? null : healthPause(account.status, account.syncWait !== null)
  const title =
    health.state === 'lost'
      ? t('Backup health: {n} files can no longer be retrieved from iCloud', {
          count: health.unrecoverable,
          n: formatNumber(health.unrecoverable),
          defaultValue_one: 'Backup health: {n} file can no longer be retrieved from iCloud',
        })
      : health.state === 'ok'
        ? t('Backup health: everything verified')
        : health.state === 'checking'
          ? t('Backup health: some still being verified')
          : health.state === 'first_sync'
            ? t('Backup health: first sync; downloads verified')
            : t('Backup health: turned off, not verified')
  const first =
    health.state === 'ok' && health.fullyConfirmedAt
      ? t('All {n} files are here and match what was downloaded; last full verification {when}.', {
          count: health.files,
          n: formatNumber(health.files),
          when: daysAgo(health.fullyConfirmedAt, i18n.language),
          defaultValue_one:
            'The {n} file is here and matches what was downloaded; last full verification {when}.',
        })
      : health.state === 'disabled'
        ? t(
            'Before the account was turned off, all {n} files were here and matched what was downloaded.',
            {
              count: health.files,
              n: formatNumber(health.files),
              defaultValue_one:
                'Before the account was turned off, the {n} file was here and matched what was downloaded.',
            },
          )
        : healthDetail(t, health, pause)
  const second = t(
    '{awaiting} waiting to download again, {lost} no longer retrievable from iCloud. Shared Albums are counted only here, not in Backup health on the Overview tab.',
    {
      awaiting: formatNumber(health.awaitingDownload),
      lost: formatNumber(health.unrecoverable),
    },
  )
  const icon =
    health.state === 'lost' ? (
      <HealthLostIcon className="mt-0.5 shrink-0 text-st-warn" />
    ) : health.state === 'ok' ? (
      <HealthOkIcon className="mt-0.5 shrink-0 text-st-ok" />
    ) : (
      <HealthCheckingIcon className="mt-0.5 shrink-0 text-muted-foreground" />
    )
  return (
    <div className="flex items-start gap-3 border-t border-border pt-3">
      {icon}
      <div className="flex min-w-0 flex-1 flex-col items-start gap-1">
        <p>
          <span className="block font-semibold tabular-nums">{title}</span>
          <span className="block max-w-[640px] text-cap text-muted-foreground tabular-nums">
            {t('{first} {second}', { context: 'sentences', first, second })}
          </span>
        </p>
        {health.unrecoverable > 0 ? (
          <Button
            variant="secondary"
            size="sm"
            aria-haspopup="dialog"
            onClick={() => setOpen(true)}
          >
            {t('View these {n} files', {
              count: health.unrecoverable,
              n: formatNumber(health.unrecoverable),
              defaultValue_one: 'View this file',
            })}
          </Button>
        ) : null}
      </div>
      {health.unrecoverable > 0 || open ? (
        <UnrecoverableDialog
          target={{
            id: account.id,
            name: account.name,
            owner: account.owner,
            canRecheck: account.canManage,
          }}
          group="shared_albums"
          open={open}
          onOpenChange={setOpen}
        />
      ) : null}
    </div>
  )
}
