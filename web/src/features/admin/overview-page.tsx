import type { ReactNode } from 'react'
import { Trans, useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { useManagedAccounts, useSyncControl } from '@/api/accounts'
import { errorMessage, serverText } from '@/api/errors'
import { useActivity, useStorage } from '@/api/overview'
import { useRemindLater, useUpdateStatus } from '@/api/updates'
import { useAttention, useCurrentUser, useNotifications, useVaultSummary } from '@/api/queries'
import type {
  AccountSummary,
  ActivityTone,
  Attention,
  Notification,
  StorageDisk,
  StorageRoot,
} from '@/api/types'
import {
  AlertCircleIcon,
  DiskIcon,
  FolderIcon,
  FreeSpaceIcon,
  IdCardIcon,
  KeyIcon,
  ShieldIcon,
  UpgradeIcon,
} from '@/components/icons/icons'
import {
  actionLabel,
  bodyParagraphs,
  noticePath,
  notificationAction,
  notificationText,
  TitleWithPath,
} from '@/components/shell/notification-center'
import { PageBody, PageHeader } from '@/components/shell/page'
import { PersonAvatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Progress } from '@/components/ui/progress'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { Dot } from '@/components/ui/status'
import { AccountPill } from '@/features/admin/accounts/account-pill'
import { HealthState } from '@/features/backup-health/parts'
import { storageAnchor, useScrollToAnchor } from '@/features/capacity/anchor'
import { DiskList } from '@/features/capacity/storage-section'
import { toast } from '@/components/ui/toast'
import { adminDescription } from '@/i18n/labels'
import { formatBytes, formatDay, formatNumber, formatWhen } from '@/lib/format'
import { cn } from '@/lib/utils'
import { notificationMessages } from '@/i18n/server-messages'
import { paths } from '@/app/paths'

type T = ReturnType<typeof useTranslation>['t']

/**
 * Administration › Overview: what needs attention, each account's backup,
 * the vault, a new version, storage and recent activity. On phones it is also
 * the way into the other administration pages (there is no sidebar).
 */
export function Component() {
  const { t } = useTranslation()
  const accounts = useManagedAccounts()
  const items = accounts.data?.items ?? []
  const count = (test: (a: AccountSummary) => boolean) => items.filter(test).length
  const summary =
    accounts.data && items.length > 0
      ? t('{count} iCloud accounts: {ok} OK, {syncing} syncing, {attention} need attention', {
          count: items.length,
          ok: count((a) => a.status === 'ok'),
          syncing: count((a) => a.status === 'syncing' || a.status === 'new'),
          attention: count((a) => a.status === 'needs_reauth' || a.status === 'error'),
          defaultValue_one:
            '{count} iCloud account: {ok} OK, {syncing} syncing, {attention} need attention',
        })
      : adminDescription(t, 'overview')
  return (
    <PageBody>
      <PageHeader title={t('Overview')} description={summary} />
      <div className="flex min-w-0 flex-col gap-8">
        <AttentionSection />
        <BackupSection accounts={accounts} />
        <StorageSection accounts={items} />
        {/* Before any account there is nothing in the vault to show. */}
        {items.length > 0 ? <VaultSection /> : null}
        <UpdateCard />
        <ActivitySection />
      </div>
    </PageBody>
  )
}

function SectionTitle({
  id,
  children,
  sub,
  more,
}: {
  id: string
  children: ReactNode
  /** A short line beside the heading (desktops) or under it (phones). */
  sub?: ReactNode
  more?: ReactNode
}) {
  return (
    <div className="flex items-center justify-between gap-3">
      <div className="flex min-w-0 flex-wrap items-baseline gap-x-3 gap-y-0.5 px-1">
        <h2 id={id} className="text-lg font-semibold">
          {children}
        </h2>
        {sub ? (
          <span className="text-sm text-muted-foreground max-md:basis-full">{sub}</span>
        ) : null}
      </div>
      {more}
    </div>
  )
}

function attentionLook(code: string): { icon: ReactNode; tone: 'warn' | 'err' } {
  if (code === 'account.needs_reauth') return { icon: <KeyIcon size={18} />, tone: 'warn' }
  if (code === 'storage.running_low') return { icon: <DiskIcon size={18} />, tone: 'warn' }
  if (code.startsWith('sync.')) return { icon: <AlertCircleIcon size={18} />, tone: 'err' }
  if (code.startsWith('tls.')) return { icon: <ShieldIcon size={18} />, tone: 'warn' }
  if (code === 'account.folder_move_failed') return { icon: <FolderIcon size={18} />, tone: 'warn' }
  return { icon: <AlertCircleIcon size={18} />, tone: 'warn' }
}

/**
 * An account `GET /attention` lists without a notification that asks for
 * action (one that stopped before any administrator existed, or whose
 * notice was read), worded as that notification would be.
 */
function attentionNotice(account: Attention['accounts'][number]): Notification {
  const reauth = account.status === 'needs_reauth'
  return {
    id: `attention-${account.id}`,
    code: reauth ? 'account.needs_reauth' : 'sync.failed',
    title: reauth
      ? notificationMessages['account.needs_reauth'].title
      : notificationMessages['sync.failed'].title,
    body: null,
    args: { account: account.name },
    severity: reauth ? 'warning' : 'error',
    needsAction: true,
    createdAt: '',
    readAt: null,
    account: { id: account.id, name: account.name },
    link: { kind: 'account', accountId: account.id },
  }
}

/** An account whose folders didn't move, or stopped half way, as a notice of its own. */
function folderNotice(account: Attention['folders'][number]): Notification {
  return {
    id: `attention-folders-${account.id}`,
    code: 'account.folder_move_failed',
    title: notificationMessages['account.folder_move_failed'].title,
    body: null,
    args: { account: account.name },
    severity: account.state === 'stuck' ? 'error' : 'warning',
    needsAction: true,
    createdAt: '',
    readAt: null,
    account: { id: account.id, name: account.name },
    link: { kind: 'account', accountId: account.id },
  }
}

/**
 * A disk `GET /attention` lists as full within 7 days without an unread
 * notice about it (the notice was read), worded as that notice would be,
 * with the figures of `GET /storage` when they are there.
 */
function diskNotice(
  disk: NonNullable<Attention['storage']>[number],
  figures: StorageDisk | undefined,
): Notification {
  const variant =
    disk.days === 0
      ? notificationMessages['storage.running_low.today']
      : disk.days === 1
        ? notificationMessages['storage.running_low.one_day']
        : notificationMessages['storage.running_low']
  const daily = figures?.forecast.dailyBytes
  return {
    id: `attention-disk-${disk.path}`,
    code: 'storage.running_low',
    title: variant.title,
    body: figures && daily ? variant.body : null,
    args: {
      path: disk.path,
      paths: disk.paths,
      days: disk.days,
      ...(figures && daily ? { freeBytes: figures.freeBytes, dailyBytes: daily } : {}),
    },
    severity: 'warning',
    needsAction: true,
    createdAt: '',
    readAt: null,
    account: null,
    link: { kind: 'overview', section: 'storage' },
  }
}

/**
 * What needs someone: the notifications that ask for action, and every
 * account and disk `GET /attention` lists that none of them is about; the
 * disks about to be full first, as they hold up every account on them.
 */
function AttentionSection() {
  const { t } = useTranslation()
  const notes = useNotifications('needs_action')
  const attention = useAttention()
  const storage = useStorage()
  const noted = (notes.data?.items ?? []).filter((item) => item.needsAction)
  const covered = new Set(
    noted.flatMap((item) => (item.link?.kind === 'account' ? [item.link.accountId] : [])),
  )
  const coveredDisks = new Set(noted.flatMap((item) => noticePath(item) ?? []))
  const figuresOf = (path: string) =>
    storage.data?.disks?.find((disk) => disk.paths.some((p) => p.path === path))
  const isDisk = (item: Notification) => item.code === 'storage.running_low'
  const items = [
    ...noted.filter(isDisk),
    ...(attention.data?.storage ?? [])
      .filter((disk) => !coveredDisks.has(disk.path))
      .map((disk) => diskNotice(disk, figuresOf(disk.path))),
    ...noted.filter((item) => !isDisk(item)),
    ...(attention.data?.accounts ?? [])
      .filter((account) => !covered.has(account.id))
      .map(attentionNotice),
    ...(attention.data?.folders ?? [])
      .filter((account) => !covered.has(account.id))
      .map(folderNotice),
  ]
  // Nothing needs attention: no section (the summary under the title says how the accounts are).
  if (!notes.isPending && !notes.isError && items.length === 0) return null
  return (
    <section aria-labelledby="ov-attention" className="flex flex-col gap-3.5">
      <SectionTitle id="ov-attention">{t('Needs attention', { context: 'heading' })}</SectionTitle>
      {notes.isPending ? (
        <Skeleton className="h-24 rounded-xl" />
      ) : notes.isError ? (
        <ErrorState as="h3" title={t("Couldn't load this")} details={errorMessage(t, notes.error)}>
          {t('Try again in a moment.')}
        </ErrorState>
      ) : (
        <Card className="overflow-hidden p-0">
          <ul className="m-0 list-none p-0">
            {items.map((item, index) => (
              <AttentionItem key={item.id} item={item} first={index === 0} />
            ))}
          </ul>
        </Card>
      )}
    </section>
  )
}

const tileTone = {
  warn: 'bg-st-warn-bg text-st-warn',
  err: 'bg-st-err-bg text-st-err',
}

function AttentionItem({ item, first }: { item: Notification; first: boolean }) {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const text = notificationText(t, item)
  const look = attentionLook(item.code)
  const action = notificationAction(item.link, user.role)
  const accountId = item.link?.kind === 'account' ? item.link.accountId : null
  const retry = useSyncControl(accountId ?? '')
  return (
    <li
      className={cn(
        'flex flex-wrap items-center gap-x-4 gap-y-3 px-5 py-4',
        !first && 'border-t border-border',
      )}
    >
      <span
        aria-hidden="true"
        className={cn(
          'grid size-9 flex-none place-items-center rounded-[10px]',
          tileTone[look.tone],
        )}
      >
        {look.icon}
      </span>
      <div className="flex min-w-[12rem] flex-1 flex-col gap-0.5">
        <p className="font-semibold">
          <TitleWithPath title={text.title} path={noticePath(item)} />
        </p>
        {text.body
          ? bodyParagraphs(t, item, text.body).map((paragraph, index) => (
              <p key={index} className="text-sm text-muted-foreground">
                {paragraph}
              </p>
            ))
          : null}
      </div>
      <div className="flex flex-none items-center gap-2">
        {item.code.startsWith('sync.failed') && accountId ? (
          <>
            <Button asChild variant="ghost" size="sm">
              <Link to={paths.account(accountId)}>{t('Details')}</Link>
            </Button>
            <Button
              size="sm"
              disabled={retry.isPending}
              onClick={() =>
                retry.mutate('start', {
                  onSuccess: () => toast({ title: t('Syncing again') }),
                  onError: (error) => toast({ title: errorMessage(t, error) }),
                })
              }
            >
              {t('Retry')}
            </Button>
          </>
        ) : action ? (
          <Button asChild size="sm">
            <Link to={action.to}>{actionLabel(t, action.kind)}</Link>
          </Button>
        ) : null}
      </div>
    </li>
  )
}

/** Each account's backup, as cards. */
function BackupSection({ accounts }: { accounts: ReturnType<typeof useManagedAccounts> }) {
  const { t } = useTranslation()
  return (
    <section aria-labelledby="ov-backups" className="flex flex-col gap-3.5">
      <SectionTitle
        id="ov-backups"
        more={
          <Button asChild variant="ghost" size="sm">
            <Link to={paths.accounts}>{t('All accounts')}</Link>
          </Button>
        }
      >
        {t('iCloud account backups')}
      </SectionTitle>
      {accounts.isPending ? (
        <div className="grid grid-cols-1 gap-3 min-[1100px]:grid-cols-2">
          <Skeleton className="h-36 rounded-xl" />
          <Skeleton className="h-36 rounded-xl" />
        </div>
      ) : accounts.isError ? (
        <ErrorState
          as="h3"
          title={t("Couldn't load this")}
          details={errorMessage(t, accounts.error)}
        >
          {t('Try again in a moment.')}
        </ErrorState>
      ) : accounts.data.items.length === 0 ? (
        <EmptyState
          as="h3"
          icon={<IdCardIcon />}
          title={t('No iCloud accounts yet')}
          action={
            <Button asChild size="sm" variant="primary">
              <Link to="/link?admin=1">{t('Add iCloud account')}</Link>
            </Button>
          }
        >
          {t('Add the first one; its photos start backing up right away.')}
        </EmptyState>
      ) : (
        <ul className="m-0 flex list-none flex-col overflow-hidden rounded-2xl border border-border bg-card p-0 [&>li+li]:border-t [&>li+li]:border-border">
          {accounts.data.items.map((account) => (
            <li key={account.id} className="flex min-w-0">
              <BackupRow account={account} />
            </li>
          ))}
        </ul>
      )}
    </section>
  )
}

function lastSuccessText(t: T, account: AccountSummary): string {
  if (!account.lastSuccessAt) return t('First sync')
  if (account.status === 'disabled') return formatDay(account.lastSuccessAt)
  return formatWhen(account.lastSuccessAt)
}

/**
 * One account's backup on a row: who it is, its photos (or the first sync's
 * progress), its state and when it last succeeded (phones: the photos and
 * the state).
 */
function BackupRow({ account }: { account: AccountSummary }) {
  const { t } = useTranslation()
  const sync = account.sync
  const first = !account.lastSuccessAt && sync?.total
  const photos = first
    ? t('{done} / {total}', {
        done: formatNumber(sync.done),
        total: formatNumber(sync.total ?? 0),
      })
    : t('{n} items', {
        count: account.itemCount,
        n: formatNumber(account.itemCount),
        defaultValue_one: '{n} item',
      })
  const label = 'text-cap text-muted-foreground'
  // The backup of files, for those who see the account's files.
  const files = account.files
    ? account.files.enabled || account.files.fileCount > 0
      ? formatNumber(account.files.fileCount)
      : t('Not on')
    : null
  return (
    <Link
      to={paths.account(account.id)}
      className={cn(
        'grid min-h-[60px] w-full grid-cols-[minmax(0,1fr)_auto] items-center gap-x-4 gap-y-1 px-5 py-3 hover:bg-muted md:grid-cols-[minmax(0,1.3fr)_minmax(0,0.7fr)_minmax(110px,auto)_minmax(0,1.5fr)_minmax(0,0.75fr)]',
        files !== null &&
          'md:grid-cols-[minmax(0,1.2fr)_minmax(0,0.6fr)_minmax(0,0.5fr)_minmax(110px,auto)_minmax(0,1.5fr)_minmax(0,0.7fr)]',
      )}
    >
      <span className="flex min-w-0 items-center gap-3">
        <PersonAvatar person={account.owner} />
        <span className="flex min-w-0 flex-col">
          <span className="truncate font-semibold">{account.name}</span>
          <span className="truncate text-cap text-muted-foreground max-md:hidden">
            {account.appleId}
          </span>
          <span className="truncate text-cap text-muted-foreground tabular-nums md:hidden">
            {photos}
          </span>
        </span>
      </span>
      <span className="flex min-w-0 flex-col max-md:hidden">
        <span className={label}>{t('Photos')}</span>
        <span className="text-sm tabular-nums">{photos}</span>
      </span>
      {files !== null ? (
        <span className="flex min-w-0 flex-col max-md:hidden">
          <span className={label}>{t('Files')}</span>
          <span className="text-sm tabular-nums">{files}</span>
        </span>
      ) : null}
      <span className="flex justify-end md:justify-start">
        <AccountPill account={account} />
      </span>
      <span className="flex min-w-0 flex-col max-md:hidden">
        <span className={label}>{t('Backup health')}</span>
        <HealthState health={account.backupHealth} short className="text-sm text-balance" />
      </span>
      <span className="flex min-w-0 flex-col max-md:hidden">
        <span className={label}>{t('Last success', { context: 'card' })}</span>
        <span
          className={cn(
            'text-sm tabular-nums',
            account.status === 'needs_reauth' && 'text-st-warn',
            account.status === 'error' && 'text-st-err',
          )}
        >
          {lastSuccessText(t, account)}
        </span>
      </span>
    </Link>
  )
}

/** What the vault keeps that iCloud no longer has, and the ways to the vault's pages. */
function VaultSection() {
  const { t } = useTranslation()
  const vault = useVaultSummary().data
  return (
    <section aria-labelledby="ov-vault" className="flex flex-col gap-3.5">
      <SectionTitle id="ov-vault">{t('Vault')}</SectionTitle>
      <Card className="flex flex-wrap items-center gap-x-10 gap-y-4 p-5 max-md:p-4">
        <div className="flex flex-wrap gap-x-10 gap-y-3">
          <div className="flex flex-col">
            <span className="text-figure text-primary tabular-nums">
              {vault ? formatBytes(vault.freedBytes) : '—'}
            </span>
            <span className="text-cap text-muted-foreground">{t('Freed in iCloud')}</span>
          </div>
          <div className="flex flex-col">
            <span className="text-figure tabular-nums">
              {vault
                ? t('{n} photos', {
                    count: vault.onlyInVaultCount,
                    n: formatNumber(vault.onlyInVaultCount),
                    defaultValue_one: '{n} photo',
                  })
                : '—'}
            </span>
            <span className="text-cap text-muted-foreground">{t('Kept only here')}</span>
          </div>
        </div>
        <p className="flex-[1_1_320px] text-sm text-muted-foreground">
          {t(
            'These photos are no longer in iCloud and the vault keeps them as always; in the timeline and albums they look like any other photo.',
          )}
        </p>
        <div className="flex flex-[1_0_100%] flex-wrap items-center gap-2">
          <Button asChild size="sm" variant="secondary">
            <Link to="/free-space">
              <FreeSpaceIcon size={16} />
              {t('Free up iCloud storage')}
            </Link>
          </Button>
          <Button asChild size="sm" variant="ghost">
            <Link to={paths.vault}>{t('Backup health and space')}</Link>
          </Button>
          <Button asChild size="sm" variant="ghost">
            <Link to="/left-icloud">{t('Recently deleted in iCloud')}</Link>
          </Button>
          <Button asChild size="sm" variant="ghost">
            <Link to="/trash">{t('Trash')}</Link>
          </Button>
        </div>
      </Card>
    </section>
  )
}

/** A new version, for administrators; not something that needs attention. */
function UpdateCard() {
  const { t } = useTranslation()
  const status = useUpdateStatus().data
  const remindLater = useRemindLater()
  const available = status?.available
  if (!status?.remind || !available) return null
  return (
    <Card className="flex flex-col gap-3.5 p-5">
      <div className="flex items-start gap-3">
        <span
          aria-hidden="true"
          className="grid size-9 flex-none place-items-center rounded-[10px] bg-primary-soft text-primary-soft-foreground"
        >
          <UpgradeIcon size={18} />
        </span>
        <div className="flex flex-col gap-0.5">
          <h2 className="text-md font-semibold">
            {t('Version {version} is available', { version: available.version })}
          </h2>
          <p className="text-cap text-muted-foreground">
            {t('Current {current}; the new version came out {date}', {
              current: status.current.version,
              date: formatDay(available.publishedAt),
            })}
          </p>
        </div>
      </div>
      {available.summary ? <p className="text-sm">{available.summary}</p> : null}
      <div className="flex flex-wrap items-center gap-2">
        <Button asChild size="sm">
          <Link to={paths.about}>{t("See what's new")}</Link>
        </Button>
        <Button
          size="sm"
          variant="ghost"
          disabled={remindLater.isPending}
          onClick={() => remindLater.mutate()}
        >
          {t('Remind me later')}
        </Button>
      </div>
    </Card>
  )
}

const avatarBar = ['bg-avatar-1', 'bg-avatar-2', 'bg-avatar-3', 'bg-avatar-4'] as const

/**
 * Where the backups are, how much room is left and how long it lasts: a card
 * per disk; a server from before the capacity forecast sends no disks, and
 * the older card shows its roots.
 */
function StorageSection({ accounts }: { accounts: AccountSummary[] }) {
  const { t } = useTranslation()
  const storage = useStorage()
  const disks = storage.data?.disks
  const wanted = useScrollToAnchor(storageAnchor, !storage.isPending)
  if (storage.data && !disks) return <StorageCard accounts={accounts} />
  return (
    <section
      id={storageAnchor}
      aria-labelledby="ov-storage"
      // The page puts the section in view itself when the address asks for it.
      data-keep-scroll={wanted ? '' : undefined}
      className="flex scroll-mt-24 flex-col gap-3.5"
    >
      <SectionTitle
        id="ov-storage"
        sub={t('How full each disk is, and how long it lasts at the recent pace')}
      >
        {t('Storage')}
      </SectionTitle>
      {storage.isPending ? (
        <Skeleton className="h-48 rounded-2xl" />
      ) : storage.isError ? (
        <ErrorState
          as="h3"
          title={t("Couldn't load this")}
          details={errorMessage(t, storage.error)}
        >
          {t('Try again in a moment.')}
        </ErrorState>
      ) : disks ? (
        <DiskList summary={{ ...storage.data, disks }} accounts={accounts} />
      ) : null}
    </section>
  )
}

/** Where the backups are and how much room is left (a server from before the capacity forecast). */
function StorageCard({ accounts }: { accounts: AccountSummary[] }) {
  const { t } = useTranslation()
  const storage = useStorage()
  const colour = (id: string, disabled: boolean): string => {
    if (disabled) return 'bg-st-off-dot'
    const owner = accounts.find((a) => a.id === id)?.owner?.avatarColor ?? 0
    return avatarBar[owner]
  }
  // Files apart from photos once any account backs them up (or a server that splits them).
  const split =
    !!storage.data?.totals &&
    (storage.data.totals.filesBytes > 0 || accounts.some((a) => a.files?.enabled))
  return (
    <Card className="flex flex-col gap-4 p-5">
      <h2 className="text-lg font-semibold">{t('Storage')}</h2>
      {storage.isPending ? (
        <Skeleton className="h-40 rounded-lg" />
      ) : storage.isError ? (
        <p className="text-sm text-muted-foreground">{errorMessage(t, storage.error)}</p>
      ) : (
        <>
          {storage.data.roots.map((root, index) =>
            split && !(root.totalBytes > 0 && root.freeBytes < root.totalBytes * lowShare) ? (
              <StorageSplitView
                key={root.path}
                root={root}
                first={index === 0}
                accounts={accounts}
              />
            ) : (
              <StorageRootView key={root.path} root={root} first={index === 0} colour={colour} />
            ),
          )}
          <p className="flex items-center justify-between gap-3 border-t border-border pt-4 text-cap text-muted-foreground">
            <span className="flex items-center gap-2.5">
              {split ? (
                <span aria-hidden="true" className="size-2 rounded-full bg-c-cache" />
              ) : null}
              {t('Thumbnails and previews ({path})', { path: storage.data.cache.path })}
            </span>
            <span className="tabular-nums">{formatBytes(storage.data.cache.usedBytes)}</span>
          </p>
        </>
      )}
    </Card>
  )
}

/** A disk is short of space when less than this share is free. */
const lowShare = 0.05

/**
 * A disk with photos and files apart: one bar in two parts (photos, files),
 * and each account's photos and files (docs/api/overview.md).
 */
function StorageSplitView({
  root,
  first,
  accounts,
}: {
  root: StorageRoot
  first: boolean
  accounts: AccountSummary[]
}) {
  const { t } = useTranslation()
  const photos = root.accounts.reduce((sum, a) => sum + a.photosBytes, 0)
  const files = root.accounts.reduce((sum, a) => sum + a.filesBytes, 0)
  const used = photos + files
  const unknown = root.totalBytes <= 0
  const low = !unknown && root.freeBytes < root.totalBytes * lowShare
  const width = (bytes: number) => (el: HTMLSpanElement | null) => {
    if (el) el.style.width = `${(bytes / root.totalBytes) * 100}%`
  }
  const filesOf = (id: string, bytes: number) => {
    if (bytes > 0) return formatBytes(bytes)
    const account = accounts.find((a) => a.id === id)
    return account?.files && !account.files.enabled ? t('Not on') : '—'
  }
  return (
    <div className={cn('flex flex-col gap-3', !first && 'border-t border-border pt-4')}>
      <p className="flex items-baseline justify-between gap-3">
        {unknown ? (
          <Trans
            i18nKey="<big>{used}</big> used; the disk's free space can't be read"
            values={{ used: formatBytes(used) }}
            components={{
              big: <span className="text-lg font-semibold text-foreground tabular-nums" />,
            }}
            parent="span"
            className="text-sm text-muted-foreground"
          />
        ) : (
          <Trans
            i18nKey="<big>{used}</big> used, {free} left"
            values={{ used: formatBytes(used), free: formatBytes(root.freeBytes) }}
            components={{
              big: <span className="text-lg font-semibold text-foreground tabular-nums" />,
            }}
            parent="span"
            className={cn('text-sm text-muted-foreground', low && 'text-st-err')}
          />
        )}
        <span className="mono text-cap text-muted-foreground">{root.path}</span>
      </p>
      {unknown ? null : (
        <div
          role="img"
          aria-label={t('{path}: {photos} of photos and {files} of files used, {free} left', {
            path: root.path,
            photos: formatBytes(photos),
            files: formatBytes(files),
            free: formatBytes(root.freeBytes),
          })}
          className="flex h-2 gap-px overflow-hidden rounded-full bg-muted-2"
        >
          <span ref={width(photos)} className="h-full bg-c-photos" />
          <span ref={width(files)} className="h-full bg-c-files" />
        </div>
      )}
      <ul className="m-0 flex list-none flex-col gap-1.5 p-0 text-sm">
        <li className="flex items-center gap-2.5">
          <span aria-hidden="true" className="size-2 rounded-full bg-c-photos" />
          <span className="flex-1">{t('Photos and videos')}</span>
          <span className="text-muted-foreground tabular-nums">{formatBytes(photos)}</span>
        </li>
        <li className="flex items-center gap-2.5">
          <span aria-hidden="true" className="size-2 rounded-full bg-c-files" />
          <span className="flex-1">{t('Files (iCloud Drive)')}</span>
          <span className="text-muted-foreground tabular-nums">{formatBytes(files)}</span>
        </li>
      </ul>
      {root.accounts.length > 0 ? (
        <table className="w-full border-collapse text-sm">
          <thead>
            <tr className="text-left text-cap text-muted-foreground">
              <th scope="col" className="border-b border-border py-1.5 font-semibold">
                {t('iCloud account')}
              </th>
              <th scope="col" className="border-b border-border py-1.5 text-right font-semibold">
                {t('Photos')}
              </th>
              <th scope="col" className="border-b border-border py-1.5 text-right font-semibold">
                {t('Files')}
              </th>
            </tr>
          </thead>
          <tbody>
            {root.accounts.map((a) => (
              <tr key={a.id}>
                <td className="border-b border-border py-2 [tr:last-child>&]:border-b-0">
                  {a.disabled ? t('{account} (disabled)', { account: a.name }) : a.name}
                </td>
                <td className="border-b border-border py-2 text-right text-muted-foreground tabular-nums [tr:last-child>&]:border-b-0">
                  {formatBytes(a.photosBytes)}
                </td>
                <td className="border-b border-border py-2 text-right text-muted-foreground tabular-nums [tr:last-child>&]:border-b-0">
                  {filesOf(a.id, a.filesBytes)}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      ) : null}
    </div>
  )
}

function StorageRootView({
  root,
  first,
  colour,
}: {
  root: StorageRoot
  first: boolean
  colour: (id: string, disabled: boolean) => string
}) {
  const { t } = useTranslation()
  const used = root.accounts.reduce((sum, a) => sum + a.usedBytes, 0)
  const only = root.accounts[0]
  // The server could not read the disk: both sizes are 0.
  const unknown = root.totalBytes <= 0
  if (!unknown && root.freeBytes < root.totalBytes * lowShare) {
    return (
      <div className={cn('flex flex-col gap-2', !first && 'border-t border-border pt-4')}>
        <p className="flex items-center justify-between gap-3">
          <span className="mono text-cap text-muted-foreground">{root.path}</span>
          <span className="text-sm font-semibold text-st-err tabular-nums">
            {t('{size} left', { size: formatBytes(root.freeBytes) })}
          </span>
        </p>
        <Progress
          value={100 - (root.freeBytes / root.totalBytes) * 100}
          tone="err"
          label={t('{path}: {used} used, {free} left', {
            path: root.path,
            used: formatBytes(root.totalBytes - root.freeBytes),
            free: formatBytes(root.freeBytes),
          })}
        />
        {only ? (
          <p className="text-cap text-muted-foreground">
            {root.accounts.length === 1
              ? t("{account}'s backup folder is here, using {size}", {
                  account: only.name,
                  size: formatBytes(only.usedBytes),
                })
              : t('{count} backup folders are here, using {size}', {
                  count: root.accounts.length,
                  size: formatBytes(used),
                })}
          </p>
        ) : null}
      </div>
    )
  }
  return (
    <div className={cn('flex flex-col gap-3', !first && 'border-t border-border pt-4')}>
      <p className="flex items-baseline justify-between gap-3">
        {unknown ? (
          <Trans
            i18nKey="<big>{used}</big> used; the disk's free space can't be read"
            values={{ used: formatBytes(used) }}
            components={{
              big: <span className="text-lg font-semibold text-foreground tabular-nums" />,
            }}
            parent="span"
            className="text-sm text-muted-foreground"
          />
        ) : (
          <Trans
            i18nKey="<big>{used}</big> used, {free} left"
            values={{ used: formatBytes(used), free: formatBytes(root.freeBytes) }}
            components={{
              big: <span className="text-lg font-semibold text-foreground tabular-nums" />,
            }}
            parent="span"
            className="text-sm text-muted-foreground"
          />
        )}
        <span className="mono text-cap text-muted-foreground">{root.path}</span>
      </p>
      {unknown ? null : (
        <div
          role="img"
          aria-label={t('{path}: {used} used, {free} left', {
            path: root.path,
            used: formatBytes(used),
            free: formatBytes(root.freeBytes),
          })}
          className="flex h-2 overflow-hidden rounded-full bg-muted-2"
        >
          {root.accounts.map((a) => (
            <span
              key={a.id}
              className={cn('h-full', colour(a.id, a.disabled))}
              style={{ width: `${(a.usedBytes / root.totalBytes) * 100}%` }}
            />
          ))}
        </div>
      )}
      <ul className="m-0 flex list-none flex-col gap-2 p-0">
        {root.accounts.map((a) => (
          <li key={a.id} className="flex items-center gap-2.5 text-sm">
            <span
              aria-hidden="true"
              className={cn('size-2 rounded-full', colour(a.id, a.disabled))}
            />
            <span className="flex-1">
              {a.disabled ? t('{account} (disabled)', { account: a.name }) : a.name}
            </span>
            <span className="text-muted-foreground tabular-nums">{formatBytes(a.usedBytes)}</span>
          </li>
        ))}
      </ul>
    </div>
  )
}

const activityDot: Record<ActivityTone, 'ok' | 'sync' | 'off' | 'err'> = {
  ok: 'ok',
  sync: 'sync',
  neutral: 'off',
  err: 'err',
}

function ActivitySection() {
  const { t } = useTranslation()
  const activity = useActivity(4)
  if (activity.isSuccess && activity.data.items.length === 0) return null
  return (
    <section aria-labelledby="ov-activity" className="flex flex-col gap-2">
      <SectionTitle
        id="ov-activity"
        more={
          <Button asChild variant="ghost" size="sm">
            <Link to={paths.audit}>{t('Audit log')}</Link>
          </Button>
        }
      >
        {t('Recent activity')}
      </SectionTitle>
      {activity.isPending ? (
        <Skeleton className="h-32 rounded-lg" />
      ) : activity.isError ? (
        <p className="text-sm text-muted-foreground">{errorMessage(t, activity.error)}</p>
      ) : (
        <ul className="m-0 flex list-none flex-col p-0">
          {activity.data.items.map((item) => (
            <li key={item.id} className="flex gap-3 border-b border-border py-3">
              <Dot tone={activityDot[item.tone]} className="mt-1.5" aria-hidden="true" />
              <span className="flex flex-col gap-0.5">
                <span className="text-sm">{serverText(t, item.message, item.args)}</span>
                <span className="text-cap text-muted-foreground tabular-nums">
                  {formatWhen(item.at)}
                </span>
              </span>
            </li>
          ))}
        </ul>
      )}
    </section>
  )
}
