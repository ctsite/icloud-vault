/**
 * The sync status in the top bar: a button left of the bell (phones: left of
 * the avatar) whose ring is the runs' progress and whose dot says an account
 * needs someone; it opens the accounts the person sees, each with its state,
 * its last sync or its progress, and for owners and administrators "Sync
 * now", "Retry", "Resume" or "Sign in again", with "Sync all" for those who
 * manage two or more. Desktops: a popover of thick glass; phones: a sheet
 * from the bottom. The list is `GET /accounts` (docs/api.md), kept live by
 * the event stream.
 */
import { useQueryClient } from '@tanstack/react-query'
import type { TFunction } from 'i18next'
import { Popover } from 'radix-ui'
import { useEffect, useRef, useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import {
  canAct,
  nextBoundary,
  rowState,
  runWaitEnd,
  startable,
  syncOverview,
  waitEnd,
  type RowState,
  type SyncOverview,
  type SyncRing,
} from './sync-status-logic'

import { accountsApi, invalidateAccounts } from '@/api/accounts'
import { errorMessage, hasCode, isApiError, serverText } from '@/api/errors'
import { useAccounts, useCurrentUser } from '@/api/queries'
import type { AccountSummary, Role, SyncProgress } from '@/api/types'
import { paths } from '@/app/paths'
import { CloseIcon, InfoCircleIcon, SyncIcon } from '@/components/icons/icons'
import { PersonAvatar } from '@/components/ui/avatar'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Progress } from '@/components/ui/progress'
import { Sheet, SheetClose, SheetContent, SheetTitle, SheetTrigger } from '@/components/ui/sheet'
import { Pill, StatusPill } from '@/components/ui/status'
import { toast } from '@/components/ui/toast'
import { formatComing, formatPast } from '@/features/admin/accounts/format'
import { foldersBusy } from '@/features/admin/accounts/text'
import { formatDay, formatNumber, formatTime } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

/** "A, B, C" the way the language lists things (Chinese with 、). */
function listed(t: TFunction, items: string[]): string {
  return items.reduce((list, item) => t('{list}, {item}', { list, item }))
}

/** Clauses of one line ("First sync, downloading"), joined the way the language joins them. */
function clauses(t: TFunction, items: string[]): string {
  return items.reduce((line, part) => t('{line}, {part}', { line, part }))
}

/** The accounts the person sees, the time, and what each row is doing. */
function useSyncList() {
  const user = useCurrentUser()
  const accounts = useAccounts().data?.items ?? []
  const [now, setNow] = useState(() => Date.now())
  // A 429 that came back says until when; it wins over the list until that time.
  const [waits, setWaits] = useState<ReadonlyMap<string, number>>(new Map())
  const next = nextBoundary(accounts, now, waits)
  useEffect(() => {
    // The button comes back and the line changes when a wait ends: no event says so.
    // (A wait that ended before `now` was last set fires at once.)
    if (next === null) return
    const id = window.setTimeout(() => setNow(Date.now()), Math.max(0, next - Date.now()) + 50)
    return () => window.clearTimeout(id)
  }, [next])
  return {
    accounts,
    role: user.role,
    now,
    waits,
    noteWait: (id: string, until: number) => setWaits((m) => new Map(m).set(id, until)),
  }
}

/** The overview of the list (ring, dot, counts), for the button and the panel. */
export function useSyncOverview(): (SyncOverview & { visible: boolean }) | null {
  const user = useCurrentUser()
  const list = useAccounts()
  if (!list.data) return null
  const accounts = list.data.items
  return { ...syncOverview(accounts, user.role), visible: accounts.length > 0 }
}

/** The ring drawn just inside the button: a 2 px arc from 12 o'clock, or eight dashes. */
function Ring({ ring }: { ring: SyncRing }) {
  if (ring.kind === 'none') return null
  const r = 19
  const c = 2 * Math.PI * r
  const shared = {
    cx: 22,
    cy: 22,
    r,
    fill: 'none',
    stroke: 'currentColor',
    strokeWidth: 2,
  } as const
  return (
    <svg
      aria-hidden="true"
      // Its own size: not the button's rule for icons.
      data-size="44"
      data-ring={ring.kind}
      data-value={ring.kind === 'progress' ? Math.round(ring.value * 100) : undefined}
      viewBox="0 0 44 44"
      className="pointer-events-none absolute inset-0 size-full -rotate-90"
    >
      <circle {...shared} strokeOpacity={0.16} />
      {ring.kind === 'progress' ? (
        ring.value > 0 ? (
          <circle
            {...shared}
            strokeLinecap="round"
            strokeDasharray={`${ring.value * c} ${c}`}
            className="transition-[stroke-dasharray] duration-300 ease-[var(--ease-out)] motion-reduce:transition-none"
          />
        ) : null
      ) : (
        <circle
          {...shared}
          strokeDasharray={`${c / 20} ${(c * 27) / 360}`}
          strokeDashoffset={c / 40}
        />
      )}
    </svg>
  )
}

/** "Sync status: 1 account syncing, 2 need attention". */
function buttonLabel(t: TFunction, o: SyncOverview): string {
  const parts: string[] = []
  if (o.syncing > 0) {
    parts.push(
      t('{count} accounts syncing', {
        count: o.syncing,
        defaultValue_one: '{count} account syncing',
      }),
    )
  }
  if (o.attention > 0) {
    parts.push(
      t('{count} need attention', {
        count: o.attention,
        defaultValue_one: '{count} needs attention',
      }),
    )
  }
  return parts.length > 0
    ? t('Sync status: {details}', { details: listed(t, parts) })
    : t('Sync status')
}

function SyncButton({
  overview,
  className,
  ...props
}: React.ComponentProps<'button'> & { overview: SyncOverview }) {
  const { t } = useTranslation()
  return (
    <Button
      variant="on-glass"
      size="icon-glass"
      aria-label={buttonLabel(t, overview)}
      data-sync-alert={overview.alert ? 'true' : undefined}
      className={cn('relative', className)}
      {...props}
    >
      <SyncIcon size={20} />
      <Ring ring={overview.ring} />
      {overview.alert ? (
        <span
          aria-hidden="true"
          className="absolute top-[3px] right-[3px] size-2.5 rounded-full bg-st-warn-dot shadow-[0_0_0_2px_var(--glass-selected)]"
        />
      ) : null}
    </Button>
  )
}

/**
 * The button and what it opens. Nothing for someone who sees no iCloud
 * account. Desktops: a popover under the capsule of the bell and the avatar,
 * its right edge on the capsule's; phones: a sheet.
 */
export function SyncStatus({ className }: { className?: string }) {
  const desktop = useIsDesktop()
  const overview = useSyncOverview()
  const [open, setOpen] = useState(false)
  const [offset, setOffset] = useState(0)
  const trigger = useRef<HTMLButtonElement>(null)
  if (!overview?.visible) return null
  const button = <SyncButton ref={trigger} overview={overview} className={className} />

  if (desktop) {
    return (
      <Popover.Root
        open={open}
        onOpenChange={(next) => {
          if (next) {
            // Line up with the capsule's right edge, as the bell's panel and the avatar's menu.
            const own = trigger.current
            const capsule = own?.closest('[data-glass-capsule]')
            if (own && capsule) {
              setOffset(own.getBoundingClientRect().right - capsule.getBoundingClientRect().right)
            }
          }
          setOpen(next)
        }}
      >
        <Popover.Trigger asChild>{button}</Popover.Trigger>
        <Popover.Portal>
          <Popover.Content
            align="end"
            alignOffset={offset}
            sideOffset={10}
            collisionPadding={16}
            aria-labelledby="sync-status-title"
            className="glass-thick z-50 flex max-h-[min(680px,calc(100dvh-96px))] w-[420px] max-w-[calc(100vw-32px)] flex-col overflow-hidden rounded-[18px] text-popover-foreground outline-none"
          >
            <SyncPanel onNavigate={() => setOpen(false)} />
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>
    )
  }
  return (
    <Sheet open={open} onOpenChange={setOpen}>
      <SheetTrigger asChild>{button}</SheetTrigger>
      <SyncSheetContent onNavigate={() => setOpen(false)} />
    </Sheet>
  )
}

/** The sheet alone, opened from elsewhere (the files page's "More actions" on phones). */
export function SyncStatusSheet({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  return (
    <Sheet open={open} onOpenChange={onOpenChange}>
      <SyncSheetContent onNavigate={() => onOpenChange(false)} />
    </Sheet>
  )
}

function SyncSheetContent({ onNavigate }: { onNavigate: () => void }) {
  return (
    <SheetContent
      aria-describedby="sync-status-summary"
      className="max-h-[85dvh] overflow-hidden px-3"
    >
      <SyncPanel onNavigate={onNavigate} inSheet />
    </SheetContent>
  )
}

/** What the header says under the title, and whether "Sync all" may be pressed. */
function summaryLine(t: TFunction, accounts: readonly AccountSummary[], o: SyncOverview): string {
  const allOff = o.showSyncAll && o.toStart.length === 0
  if (allOff) {
    const parts: string[] = []
    if (o.syncing > 0) parts.push(t('{count} syncing', { count: o.syncing }))
    if (o.attention > 0) {
      parts.push(
        t('{count} need attention first', {
          count: o.attention,
          defaultValue_one: '{count} needs attention first',
        }),
      )
    }
    return parts.length > 0
      ? t('{details}, none can start now', { details: listed(t, parts) })
      : t('None can start now')
  }
  const total = t('{n} iCloud accounts', {
    count: accounts.length,
    n: formatNumber(accounts.length),
    defaultValue_one: '{n} iCloud account',
  })
  const parts: string[] = []
  if (o.syncing > 0) parts.push(t('{count} syncing', { count: o.syncing }))
  if (o.attention > 0) {
    parts.push(
      t('{count} need attention', {
        count: o.attention,
        defaultValue_one: '{count} needs attention',
      }),
    )
  }
  return parts.length > 0
    ? t('{accounts}: {details}', { accounts: total, details: listed(t, parts) })
    : total
}

/** The panel: title and summary with "Sync all", the accounts, and the way to the accounts' pages. */
function SyncPanel({ onNavigate, inSheet = false }: { onNavigate: () => void; inSheet?: boolean }) {
  const { t } = useTranslation()
  const client = useQueryClient()
  const { accounts, role, now, waits, noteWait } = useSyncList()
  const overview = syncOverview(accounts, role)
  const [allBusy, setAllBusy] = useState(false)
  const [allError, setAllError] = useState<string | null>(null)
  const summary = summaryLine(t, accounts, overview)
  const viewerOnly = overview.manageable === 0

  async function syncAll() {
    if (allBusy) return
    setAllBusy(true)
    setAllError(null)
    // One after another, only those that can start now; the others are left as they are.
    const chosen = overview.toStart
    let started = 0
    let failure: unknown = null
    for (const account of chosen) {
      try {
        await accountsApi.startSync(account.id)
        started += 1
      } catch (error) {
        if (hasCode(error, 'sync.already_running')) started += 1
        else failure ??= error
      }
    }
    invalidateAccounts(client)
    setAllBusy(false)
    if (failure) setAllError(errorMessage(t, failure))
    if (started > 0) {
      const done = t('Started syncing {count} accounts', {
        count: started,
        defaultValue_one: 'Started syncing {count} account',
      })
      const others = accounts.filter((a) => canAct(a, role) && !startable(a) && !a.sync)
      const waiting = others.filter((a) => a.status === 'needs_reauth' || a.status === 'error')
      toast({
        title:
          waiting.length > 0
            ? t('{done}, {count} more need attention first', {
                done,
                count: waiting.length,
                defaultValue_one: '{done}, {count} more needs attention first',
              })
            : done,
      })
    }
  }

  const syncAllButton = overview.showSyncAll ? (
    <Button
      size={inSheet ? 'lg' : 'sm'}
      block={inSheet}
      disabled={overview.toStart.length === 0 || allBusy}
      onClick={() => void syncAll()}
    >
      {t('Sync all')}
    </Button>
  ) : null

  return (
    <>
      <div
        className={cn(
          'flex shrink-0 items-start gap-3',
          inSheet ? 'items-center px-2 pt-3.5 pb-3' : 'pt-4 pr-4 pb-3 pl-5',
        )}
      >
        <div className="min-w-0 flex-1">
          {inSheet ? (
            <SheetTitle className="text-[19px] leading-7 font-semibold">
              {t('Sync status')}
            </SheetTitle>
          ) : (
            <h2 id="sync-status-title" className="text-[19px] leading-7 font-semibold">
              {t('Sync status')}
            </h2>
          )}
          <p id="sync-status-summary" className="text-cap text-muted-foreground tabular-nums">
            {summary}
          </p>
        </div>
        {inSheet ? (
          <SheetClose asChild>
            <Button variant="quiet" size="touch" aria-label={t('Close')}>
              <CloseIcon />
            </Button>
          </SheetClose>
        ) : (
          syncAllButton
        )}
      </div>
      {allError ? (
        <p role="alert" className="mx-5 mb-2 text-cap text-st-err">
          {allError}
        </p>
      ) : null}
      <ul
        aria-label={t('iCloud accounts')}
        className="m-0 min-h-0 flex-1 list-none overflow-y-auto overscroll-contain p-0"
      >
        {accounts.map((account) => (
          <SyncRow
            key={account.id}
            account={account}
            role={role}
            now={now}
            waitOverride={waits.get(account.id)}
            onWait={(until) => noteWait(account.id, until)}
            onNavigate={onNavigate}
            inSheet={inSheet}
          />
        ))}
      </ul>
      {inSheet && syncAllButton ? (
        <div className="shrink-0 border-t border-border px-2 pt-3">{syncAllButton}</div>
      ) : null}
      <div
        className={cn(
          'flex shrink-0 flex-wrap items-center gap-x-2 gap-y-1 border-t border-border text-cap text-muted-foreground',
          inSheet ? 'mt-3 px-2 pt-3' : 'px-5 pt-3 pb-3.5',
          inSheet && syncAllButton && 'mt-0 border-t-0',
        )}
      >
        <InfoCircleIcon size={16} className="shrink-0" />
        <span className="min-w-0 flex-1">
          {viewerOnly
            ? t("You're a viewer: only owners and administrators can start a sync")
            : t("Pause, cancel and the sync history are on the account's overview")}
        </span>
        <Link
          to={paths.accounts}
          onClick={onNavigate}
          className="inline-flex min-h-11 shrink-0 items-center font-medium text-primary underline underline-offset-[3px] md:min-h-0"
        >
          {t('iCloud accounts')}
        </Link>
      </div>
    </>
  )
}

/** One stage of a run: its name, a bar and its figures. */
function Phase({
  name,
  value,
  tone,
  text,
}: {
  name: string
  value: number
  tone: 'brand' | 'sync' | null
  text: string
}) {
  return (
    <>
      <span className="text-muted-foreground">{name}</span>
      {tone ? (
        <Progress value={value} tone={tone} label={name} valueText={text} />
      ) : (
        <span aria-hidden="true" className="block h-1.5 rounded-full bg-muted-2" />
      )}
      <span className="text-right tabular-nums">{text}</span>
    </>
  )
}

/** The photos and the files of a run in progress, as two bars. */
function Phases({ account, sync }: { account: AccountSummary; sync: SyncProgress }) {
  const { t } = useTranslation()
  const onFiles = sync.stage === 'files'
  const withFiles = onFiles || account.files?.enabled === true || sync.files !== null
  const photos = onFiles
    ? {
        value: 100,
        tone: 'brand' as const,
        text: t('Done, {n} items', {
          count: sync.total ?? sync.done,
          n: formatNumber(sync.total ?? sync.done),
          defaultValue_one: 'Done, {n} item',
        }),
      }
    : sync.total === null
      ? { value: 0, tone: 'sync' as const, text: t('Listing', { context: 'phase' }) }
      : {
          value: sync.total === 0 ? 100 : (sync.done / sync.total) * 100,
          tone: 'sync' as const,
          text: t('{done} / {total}', {
            done: formatNumber(sync.done),
            total: formatNumber(sync.total),
          }),
        }
  const files = !onFiles
    ? { value: 0, tone: null, text: t('Waiting', { context: 'phase' }) }
    : sync.files === null
      ? // Those who do not see the account's files see the stage, not its figures.
        { value: 0, tone: 'sync' as const, text: t('In progress') }
      : sync.files.total === null
        ? { value: 0, tone: 'sync' as const, text: t('Listing', { context: 'phase' }) }
        : {
            value: sync.files.total === 0 ? 100 : (sync.files.done / sync.files.total) * 100,
            tone: 'sync' as const,
            text: t('{done} / {total}', {
              done: formatNumber(sync.files.done),
              total: formatNumber(sync.files.total),
            }),
          }
  return (
    <div className="grid grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-x-2.5 gap-y-1 py-0.5 text-[13px] leading-5">
      <Phase name={t('Photos')} {...photos} />
      {withFiles ? <Phase name={t('Files')} {...files} /> : null}
    </div>
  )
}

/** The stage a run is at, as a clause within a line. */
function stageClause(t: TFunction, stage: SyncProgress['stage']): string {
  switch (stage) {
    case 'listing':
      return t('listing', { context: 'clause' })
    case 'downloading':
      return t('downloading', { context: 'clause' })
    case 'organizing':
      return t('organizing', { context: 'clause' })
    case 'previews':
      return t('making previews', { context: 'clause' })
    case 'files':
      return t('backing up iCloud Drive', { context: 'clause' })
  }
}

/** About how long a run still takes, as a clause. */
function leftClause(t: TFunction, seconds: number): string {
  if (seconds < 60) return t('less than a minute left')
  const minutes = Math.round(seconds / 60)
  if (minutes < 90) {
    return t('about {count} minutes left', {
      count: minutes,
      defaultValue_one: 'about {count} minute left',
    })
  }
  const hours = Math.round(minutes / 60)
  return t('about {count} hours left', {
    count: hours,
    defaultValue_one: 'about {count} hour left',
  })
}

/** The clauses of a line joined, the first letter a capital (for the languages that have them). */
function sentence(t: TFunction, parts: string[]): string {
  const line = clauses(t, parts)
  return line.charAt(0).toLocaleUpperCase() + line.slice(1)
}

/** The line under a run in progress: first sync or not, the stage, the time left, who started it. */
function runLine(
  t: TFunction,
  account: AccountSummary,
  sync: SyncProgress,
  me: string,
  now: number,
): string {
  if (runWaitEnd(sync, now) !== null) {
    return t('Apple asked to slow down; it goes on by itself shortly')
  }
  if (sync.state === 'paused') return t('Paused. Resume to go on from where it stopped.')
  const parts: string[] = []
  if (!account.lastSuccessAt) parts.push(t('first sync', { context: 'clause' }))
  if (sync.cause === 'manual' || sync.cause === 'retry') {
    // Who started it and when, instead of the stage (the bars show how far it is).
    const time = formatTime(sync.startedAt)
    parts.push(
      sync.startedBy?.id === me
        ? t('started {time} by you', { time })
        : sync.startedBy
          ? t('started {time} by {name}', { time, name: sync.startedBy.displayName })
          : t('started {time}', { time }),
    )
  } else {
    parts.push(stageClause(t, sync.stage))
  }
  if (sync.secondsLeft !== null) parts.push(leftClause(t, sync.secondsLeft))
  return sentence(t, parts)
}

/** What a row says under its name, by its state. */
function rowLine(
  t: TFunction,
  account: AccountSummary,
  state: RowState,
  manager: boolean,
  me: string,
  now: number,
): string {
  switch (state) {
    case 'ok':
      if (!account.lastSuccessAt) return t('Not synced yet')
      return account.nextRunAt
        ? t('Last synced {when}, next {next}', {
            when: formatPast(account.lastSuccessAt),
            next: formatComing(account.nextRunAt),
          })
        : t('Last synced {when}', { when: formatPast(account.lastSuccessAt) })
    case 'new':
      return t('Not synced yet')
    case 'syncing':
    case 'paused':
      return account.sync
        ? runLine(t, account, account.sync, me, now)
        : t('Listing', { context: 'phase' })
    case 'needs_reauth': {
      const date = account.statusSince ? formatDay(account.statusSince) : null
      const owner = account.owner?.displayName
      if (!date) return t('Syncing is paused until Apple is signed in to again')
      if (!owner) return t('Paused since {date}', { date })
      return manager
        ? t("Paused since {date}; the code goes to {owner}'s devices", { date, owner })
        : t('Paused since {date}; the owner, {owner}, has been told', { date, owner })
    }
    case 'error':
      return account.statusDetail
        ? serverText(t, account.statusDetail.message, account.statusDetail.args)
        : t('Paused after repeated failures')
    case 'disabled':
      return t("Not scheduled, and can't be synced by hand")
  }
}

/** Until when "Retry" waits after Apple asked to slow down, and when the schedule tries again. */
function waitLine(
  t: TFunction,
  account: AccountSummary,
  until: number,
  fromApple: boolean,
): string {
  const next = account.nextRunAt ? formatComing(account.nextRunAt) : null
  if (fromApple) {
    const time = formatTime(until)
    return next
      ? t('You can retry after {time}. Otherwise the schedule tries again {when}.', {
          time,
          when: next,
        })
      : t('You can retry after {time}.', { time })
  }
  return next
    ? t('Retry in a while. Otherwise the schedule tries again {when}.', { when: next })
    : t('Retry in a while.')
}

function SyncRow({
  account,
  role,
  now,
  waitOverride,
  onWait,
  onNavigate,
  inSheet,
}: {
  account: AccountSummary
  role: Role
  now: number
  waitOverride: number | undefined
  onWait: (until: number) => void
  onNavigate: () => void
  inSheet: boolean
}) {
  const { t } = useTranslation()
  const client = useQueryClient()
  const user = useCurrentUser()
  const [pending, setPending] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const state = rowState(account)
  const manager = canAct(account, role)
  const until = waitEnd(account, now, waitOverride)
  const fromApple = account.syncWait?.fromApple ?? true

  async function act(action: 'start' | 'resume') {
    if (pending) return
    setPending(true)
    setError(null)
    try {
      if (action === 'start') {
        await accountsApi.startSync(account.id)
        toast({ title: t('{name} started syncing', { name: account.name }) })
      } else {
        await accountsApi.syncAction(account.id, 'resume')
      }
    } catch (e) {
      // Started meanwhile (the schedule, someone else): its progress shows.
      if (hasCode(e, 'sync.already_running')) {
        // Nothing to say.
      } else if (hasCode(e, 'sync.too_soon') && isApiError(e)) {
        const at = typeof e.args.retryAt === 'string' ? Date.parse(e.args.retryAt) : NaN
        if (Number.isFinite(at)) onWait(at)
        else setError(errorMessage(t, e))
      } else {
        setError(errorMessage(t, e))
      }
    } finally {
      invalidateAccounts(client, account.id)
      setPending(false)
    }
  }

  let action: ReactNode = null
  if (!manager) {
    action = <Badge>{t('Viewer')}</Badge>
  } else if (foldersBusy(account)) {
    // Its folders are moving (or stuck): nothing starts until they are in place.
    action = null
  } else if (state === 'ok' || state === 'new') {
    action = (
      <Button size="sm" disabled={pending} onClick={() => void act('start')}>
        {t('Sync now')}
      </Button>
    )
  } else if (state === 'error') {
    action = (
      <Button size="sm" disabled={pending || until !== null} onClick={() => void act('start')}>
        {t('Retry')}
      </Button>
    )
  } else if (state === 'paused') {
    action = (
      <Button size="sm" disabled={pending} onClick={() => void act('resume')}>
        {t('Resume')}
      </Button>
    )
  } else if (state === 'needs_reauth') {
    action = (
      <Button size="sm" asChild>
        <Link to={`/accounts/${encodeURIComponent(account.id)}/verify`} onClick={onNavigate}>
          {t('Sign in again')}
        </Link>
      </Button>
    )
  }

  const move = account.folderMove
  const pill =
    state === 'paused' ? (
      <Pill tone="off">{t('Paused', { context: 'sync' })}</Pill>
    ) : move?.state === 'moving' || (move?.state === 'waiting' && move.cause === 'owner') ? (
      <Pill tone="sync">{t('Moving folders')}</Pill>
    ) : state === 'syncing' ? (
      <StatusPill status="syncing" />
    ) : (
      <StatusPill status={account.status} />
    )

  return (
    <li
      data-account={account.id}
      className={cn(
        'flex items-start gap-3 border-t border-border',
        inSheet ? 'px-2 py-3.5' : 'py-3.5 pr-4 pl-5',
      )}
    >
      <PersonAvatar person={account.owner} className="mt-px" />
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <p className="flex flex-wrap items-center gap-x-2 gap-y-1 text-[14px] leading-6">
          <Link
            to={paths.account(account.id)}
            onClick={onNavigate}
            className="-my-2.5 flex min-h-11 min-w-0 items-center font-semibold text-foreground hover:underline md:my-0 md:min-h-0"
          >
            <span className="truncate">{account.name}</span>
          </Link>
          {pill}
        </p>
        {account.sync && (state === 'syncing' || state === 'paused') ? (
          <Phases account={account} sync={account.sync} />
        ) : null}
        <p className="text-cap text-muted-foreground tabular-nums">
          {rowLine(t, account, state, manager, user.id, now)}
        </p>
        {state === 'error' && until !== null && manager ? (
          <p className="flex gap-1.5 text-cap text-muted-foreground tabular-nums">
            <InfoCircleIcon size={16} className="mt-0.5 shrink-0" />
            <span>{waitLine(t, account, until, waitOverride !== undefined || fromApple)}</span>
          </p>
        ) : null}
        {error ? (
          <p role="alert" className="text-cap text-st-err">
            {error}
          </p>
        ) : null}
      </div>
      {action ? (
        <div className={cn('flex shrink-0 items-center', inSheet ? 'min-h-11' : 'min-h-8')}>
          {action}
        </div>
      ) : null}
    </li>
  )
}
