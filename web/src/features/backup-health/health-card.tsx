/**
 * The account overview's "Backup health": one conclusion, then four tiles
 * (the last full verification, files checked by size only, files waiting to
 * download again, files no longer retrievable from iCloud), the share
 * verified recently, and what the figures cover.
 */
import { useId, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { HealthIcon } from './parts'
import {
  awaitingNote,
  healthDetail,
  healthPause,
  healthTitle,
  lastFullFigure,
  lastFullNote,
  lostNote,
  pauseText,
  recentPercent,
  scopeText,
  turnedOff,
  sizeOnlyNote,
  tileCount,
} from './text'
import { UnrecoverableDialog } from './unrecoverable-dialog'

import type { AccountDetail } from '@/api/types'
import { InfoCircleIcon, PauseCircleIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { Progress } from '@/components/ui/progress'
import { formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

interface TileProps {
  index: number
  figure: string
  label: string
  note: string
  /** Zero: the figure in the input grey and the name in the secondary colour. */
  zero?: boolean
  /** Files that only the NAS's own backup can bring back. */
  bad?: boolean
  children?: ReactNode
}

function Tile({ index, figure, label, note, zero, bad, children }: TileProps) {
  return (
    <div
      className={cn(
        'flex min-w-0 flex-col items-start px-5 pt-4 pb-[18px] max-md:px-3.5 max-md:pt-3 max-md:pb-3.5',
        index > 0 && 'md:border-l md:border-border',
        index % 2 === 1 && 'max-md:border-l max-md:border-border',
        index >= 2 && 'max-md:border-t max-md:border-border',
      )}
    >
      <dt
        className={cn(
          'order-2 mt-1 mb-0.5 text-[14px] leading-5 font-semibold',
          zero && 'text-muted-foreground',
        )}
      >
        {label}
      </dt>
      <dd
        className={cn(
          'order-1 m-0 text-[26px] leading-8 font-bold whitespace-nowrap tabular-nums max-md:text-[24px] max-md:leading-[30px]',
          zero && 'text-input',
          bad && 'text-st-warn',
        )}
      >
        {figure}
      </dd>
      <dd className="order-3 m-0 text-cap text-muted-foreground tabular-nums">{note}</dd>
      {children ? <dd className="order-4 m-0">{children}</dd> : null}
    </div>
  )
}

/** Moves to the current sync's card, above on the same tab. */
function goTo(headingId: string) {
  const heading = document.getElementById(headingId)
  if (!heading) return
  heading.setAttribute('tabindex', '-1')
  heading.focus({ preventScroll: true })
  heading.scrollIntoView({ block: 'center' })
}

export function HealthCard({
  account,
  syncHeadingId,
}: {
  account: AccountDetail
  /** The current sync's heading, for "See the current sync". */
  syncHeadingId?: string
}) {
  const { t, i18n } = useTranslation()
  const language = i18n.language
  const desktop = useIsDesktop()
  const short = !desktop
  const id = useId()
  const barId = useId()
  const [listOpen, setListOpen] = useState(false)
  const health = account.backupHealth
  const pause =
    account.status === 'disabled' ? null : healthPause(account.status, account.syncWait !== null)
  const percent = recentPercent(health)
  const disabled = turnedOff(health, account.status)
  const count = (n: number) => tileCount(t, n)
  return (
    <section aria-labelledby={id} className="flex min-w-0 flex-col gap-3">
      {desktop ? (
        <div className="flex min-h-8 flex-wrap items-baseline gap-x-3 gap-y-0.5 px-1">
          <h2 id={id} className="text-lg">
            {t('Backup health')}
          </h2>
          <span className="text-sm text-muted-foreground">
            {t('Whether the files in the vault are still there and intact')}
          </span>
        </div>
      ) : (
        <h2 id={id} className="px-1.5 text-sm font-semibold text-muted-foreground">
          {t('Backup health')}
        </h2>
      )}
      <div className="overflow-hidden rounded-2xl border border-border bg-card">
        <div
          className={cn(
            'flex flex-wrap gap-x-3.5 gap-y-3 px-5 py-[18px] max-md:p-3.5',
            desktop ? 'items-center' : 'items-start',
          )}
        >
          <HealthIcon state={health.state} />
          <div className="flex min-w-0 flex-[1_1_320px] flex-col max-md:basis-[200px]">
            <p className="text-md tabular-nums">{healthTitle(t, health)}</p>
            <p className="text-sm text-muted-foreground tabular-nums">
              {healthDetail(t, health, pause, short)}
            </p>
          </div>
          {health.unrecoverable > 0 ? (
            <Button
              variant="secondary"
              aria-haspopup="dialog"
              onClick={() => setListOpen(true)}
              className={cn(!desktop && 'h-11 w-full basis-full')}
            >
              {t('View these {n} files', {
                count: health.unrecoverable,
                n: formatNumber(health.unrecoverable),
                defaultValue_one: 'View this file',
              })}
            </Button>
          ) : null}
        </div>
        {pause ? (
          <div
            role="note"
            className="flex items-start gap-3 border-t border-border bg-muted px-5 py-3 text-[14px] leading-[22px] max-md:px-3.5"
          >
            <PauseCircleIcon className="mt-0.5 text-muted-foreground" />
            <p className="min-w-0 flex-1">
              <span className="font-semibold">{t('Verification is paused')}</span>
              <span className="block text-sm text-muted-foreground">{pauseText(t, pause)}</span>
            </p>
          </div>
        ) : null}
        <dl className="m-0 grid grid-cols-4 border-t border-border max-md:grid-cols-2">
          <Tile
            index={0}
            figure={lastFullFigure(health, disabled, language)}
            label={t('Last full verification')}
            note={lastFullNote(t, health, disabled, language, short)}
            zero={!health.fullyConfirmedAt}
          />
          <Tile
            index={1}
            figure={count(health.sizeOnly)}
            label={t('Size checked only')}
            note={sizeOnlyNote(t, short)}
            zero={health.sizeOnly === 0}
          />
          <Tile
            index={2}
            figure={count(health.awaitingDownload)}
            label={t('Waiting to download again')}
            note={awaitingNote(t, health.awaitingDownload, disabled, short)}
            zero={health.awaitingDownload === 0}
          >
            {/* Phones leave the link out: the note already says the next sync downloads them. */}
            {health.awaitingDownload > 0 && syncHeadingId && !disabled && desktop ? (
              <a
                href={`#${syncHeadingId}`}
                className="mt-1 inline-block text-[13px] leading-5 font-semibold text-primary underline underline-offset-[3px]"
                onClick={(event) => {
                  event.preventDefault()
                  goTo(syncHeadingId)
                }}
              >
                {t('See the current sync')}
              </a>
            ) : null}
          </Tile>
          <Tile
            index={3}
            figure={count(health.unrecoverable)}
            label={t('No longer retrievable from iCloud')}
            note={lostNote(t, health.unrecoverable, short)}
            zero={health.unrecoverable === 0}
            bad={health.unrecoverable > 0}
          />
        </dl>
        {disabled ? (
          <div className="border-t border-border px-5 py-3 text-sm text-muted-foreground max-md:px-3.5">
            {t(
              'The share verified in the last {days} days is not worked out for an account that is turned off.',
              { days: health.recheckDays },
            )}
          </div>
        ) : (
          <div className="flex flex-wrap items-center gap-x-3.5 gap-y-2 border-t border-border px-5 py-3 max-md:px-3.5">
            <span id={barId} className={cn('text-sm', !desktop && 'flex-1')}>
              {t('Files verified in the last {days} days', { days: health.recheckDays })}
            </span>
            {desktop ? null : (
              <span className="text-sm font-semibold tabular-nums">
                {percent === null ? '—' : `${percent}%`}
              </span>
            )}
            <Progress
              value={percent ?? 0}
              label={t('Files verified in the last {days} days', { days: health.recheckDays })}
              className={desktop ? 'min-w-40 flex-[1_1_160px]' : 'basis-full'}
            />
            {desktop ? (
              <span className="text-sm font-semibold tabular-nums">
                {percent === null ? '—' : `${percent}%`}
              </span>
            ) : null}
          </div>
        )}
      </div>
      {desktop ? (
        <p className="flex items-start gap-2 px-1 text-cap text-muted-foreground tabular-nums">
          <InfoCircleIcon size={16} className="mt-0.5 shrink-0" />
          <span>{scopeText(t, health, disabled, account.vault.onlyInVaultCount)}</span>
        </p>
      ) : null}
      {health.unrecoverable > 0 || listOpen ? (
        <UnrecoverableDialog
          target={{
            id: account.id,
            name: account.name,
            owner: account.owner,
            canRecheck: account.canManage,
          }}
          group="photos"
          open={listOpen}
          onOpenChange={setListOpen}
        />
      ) : null}
    </section>
  )
}
