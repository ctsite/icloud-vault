import type { TFunction } from 'i18next'
import { Popover } from 'radix-ui'
import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useNavigate } from 'react-router'

import {
  useChannels,
  useCurrentUser,
  useMarkAllRead,
  useMarkRead,
  useNeedsActionCount,
  useNotifications,
} from '@/api/queries'
import type { Notification, NotificationFilter, NotificationLink, Role } from '@/api/types'
import {
  FreeSpaceIcon,
  AlertCircleIcon,
  BellIcon,
  CheckIcon,
  DiskIcon,
  GearIcon,
  InfoCircleIcon,
  KeyIcon,
  PauseCircleIcon,
  SendIcon,
  ShieldIcon,
  SyncIcon,
  UpgradeIcon,
} from '@/components/icons/icons'
import { NavBellIcon } from '@/components/icons/nav-icons'
import { Count } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { SegmentedControl } from '@/components/ui/segmented'
import { Sheet, SheetContent, SheetTitle, SheetTrigger } from '@/components/ui/sheet'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { Dot, type Tone } from '@/components/ui/status'
import { serverText } from '@/api/errors'
import { formatList, formatNumber, formatWhen } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'
import { paths } from '@/app/paths'

const toneBySeverity: Record<Notification['severity'], Tone> = {
  info: 'sync',
  success: 'ok',
  warning: 'warn',
  error: 'err',
}

const iconByCode: Record<string, ReactNode> = {
  'account.needs_reauth': <KeyIcon size={18} />,
  'account.deletions_held': <PauseCircleIcon size={18} />,
  'files.deletions_held': <PauseCircleIcon size={18} />,
  'shared_album.deletions_held': <PauseCircleIcon size={18} />,
  'sync.failed': <AlertCircleIcon size={18} />,
  'sync.completed': <CheckIcon size={18} />,
  'sync.started': <SyncIcon size={18} />,
  'tls.expiring': <ShieldIcon size={18} />,
  'update.available': <UpgradeIcon size={18} />,
  'security.passkey_added': <KeyIcon size={18} />,
  'security.password_changed': <ShieldIcon size={18} />,
  'security.password_reset': <ShieldIcon size={18} />,
  'free_space.finished': <FreeSpaceIcon size={18} />,
  'free_space.partial': <FreeSpaceIcon size={18} />,
  'storage.running_low': <DiskIcon size={18} />,
}

const iconBySeverity: Record<Notification['severity'], ReactNode> = {
  info: <InfoCircleIcon size={18} />,
  success: <CheckIcon size={18} />,
  warning: <AlertCircleIcon size={18} />,
  error: <AlertCircleIcon size={18} />,
}

const tileTone: Record<Tone, string> = {
  ok: 'bg-st-ok-bg text-st-ok',
  sync: 'bg-st-sync-bg text-st-sync',
  warn: 'bg-st-warn-bg text-st-warn',
  err: 'bg-st-err-bg text-st-err',
  off: 'bg-st-off-bg text-st-off',
}

/** The wording of a notification: the server's English messages, translated. */
export function notificationText(
  t: TFunction,
  item: Notification,
): { title: string; body: string } {
  const args = { account: item.account?.name ?? '', ...item.args }
  return {
    title: serverText(t, item.title, args),
    body: item.body ? serverText(t, item.body, args) : '',
  }
}

/**
 * A body in paragraphs: an owner's notice of a disk running low ends with
 * what they can do, which stands apart (the rest is about the disk).
 */
export function bodyParagraphs(t: TFunction, item: Notification, body: string): string[] {
  if (item.code !== 'storage.running_low') return [body]
  const tail = t(
    'What you can do is empty your own trash. The rest is up to the administrators, who were notified too.',
  )
  const at = body.lastIndexOf(tail)
  if (at <= 0 || at + tail.length !== body.length) return [body]
  return [body.slice(0, at).trimEnd(), tail]
}

/** A title with the path it names in monospace (a disk's path), as everywhere paths are shown. */
export function TitleWithPath({ title, path }: { title: string; path: string | null }) {
  const at = path ? title.indexOf(path) : -1
  if (!path || at < 0) return <>{title}</>
  return (
    <>
      {title.slice(0, at)}
      <span className="font-mono text-[0.92em]">{path}</span>
      {title.slice(at + path.length)}
    </>
  )
}

/** The path a notice names in its title, when it is about a disk (its first path). */
export function noticePath(item: Notification): string | null {
  return item.code === 'storage.running_low' && typeof item.args.path === 'string'
    ? item.args.path
    : null
}

function isAdmin(role: Role): boolean {
  return role === 'admin' || role === 'super_admin'
}

export type NotificationActionKind =
  | 'account'
  | 'network'
  | 'security'
  | 'storage'
  | 'notifications'
  | 'about'
  | 'overviewStorage'
  | 'vault'

/** Where a notification's action goes; null when there is none for this role. */
export function notificationAction(
  link: NotificationLink | null,
  role: Role,
): { to: string; kind: NotificationActionKind } | null {
  if (!link) return null
  switch (link.kind) {
    case 'account': {
      const id = encodeURIComponent(link.accountId)
      return { to: paths.account(id), kind: 'account' }
    }
    case 'system':
      return isAdmin(role) ? { to: paths.system(link.section), kind: link.section } : null
    case 'about':
      return isAdmin(role) ? { to: paths.about, kind: 'about' } : null
    case 'overview':
      return isAdmin(role) ? { to: paths.overviewStorage, kind: 'overviewStorage' } : null
    case 'vault':
      return { to: paths.vault, kind: 'vault' }
  }
}

/** What the action button says. */
export function actionLabel(t: TFunction, kind: NotificationActionKind): string {
  switch (kind) {
    case 'account':
      return t('View account')
    case 'network':
      return t('Network and HTTPS')
    case 'security':
      return t('Sign-in and security')
    case 'storage':
      return t('Storage')
    case 'notifications':
      return t('Channels')
    case 'about':
      return t('About and updates')
    case 'overviewStorage':
      return t('View storage')
    case 'vault':
      return t('Open Vault')
  }
}

function NotificationItem({ item, onNavigate }: { item: Notification; onNavigate: () => void }) {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const markRead = useMarkRead()
  const navigate = useNavigate()
  const tone = toneBySeverity[item.severity]
  const { title, body } = notificationText(t, item)
  const action = notificationAction(item.link, user.role)
  const unread = item.readAt === null
  return (
    <li
      className={cn(
        'flex gap-3 border-b border-border px-5 py-3.5',
        unread ? 'bg-card' : 'bg-transparent',
      )}
    >
      <span
        aria-hidden="true"
        className={cn('grid size-8 flex-none place-items-center rounded-[9px]', tileTone[tone])}
      >
        {iconByCode[item.code] ?? iconBySeverity[item.severity]}
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <div className="flex items-baseline gap-2">
          <p className="flex-1 text-sm font-semibold">
            <TitleWithPath title={title} path={noticePath(item)} />
          </p>
          {unread ? (
            <>
              <Dot className="self-center bg-primary" aria-hidden="true" />
              <span className="sr-only">{t('Unread')}</span>
            </>
          ) : null}
        </div>
        {body
          ? bodyParagraphs(t, item, body).map((paragraph, index) => (
              <p
                key={index}
                className={cn('text-cap text-muted-foreground', index > 0 && 'mt-1.5')}
              >
                {paragraph}
              </p>
            ))
          : null}
        <div className="mt-1.5 flex items-center gap-2.5">
          <span className="flex-1 text-cap text-faint-foreground tabular-nums">
            {formatWhen(item.createdAt)}
          </span>
          {action ? (
            <Button
              variant="secondary"
              size="sm"
              onClick={() => {
                if (unread) markRead.mutate(item.id)
                onNavigate()
                void navigate(action.to)
              }}
            >
              {actionLabel(t, action.kind)}
            </Button>
          ) : null}
        </div>
      </div>
    </li>
  )
}

/** The notification centre: needs-attention and all, per-item actions, the outside channels. */
export function NotificationPanel({
  onNavigate,
  inSheet = false,
  asPage = false,
}: {
  onNavigate: () => void
  /** In a sheet the heading is also the sheet's accessible title. */
  inSheet?: boolean
  /** A page of its own (phones): the heading is the page's. */
  asPage?: boolean
}) {
  const { t } = useTranslation()
  const [filter, setFilter] = useState<NotificationFilter>('all')
  const query = useNotifications(filter)
  const counts = useNotifications('all').data
  const markAll = useMarkAllRead()
  const channels = useChannels().data?.items.filter((c) => c.enabled) ?? []
  const settingsTo = paths.notificationSettings

  return (
    <div className="flex max-h-full min-h-0 flex-col">
      <div className="flex items-center gap-1 pt-3.5 pr-2.5 pb-1.5 pl-5">
        {inSheet ? (
          <SheetTitle className="flex-1 text-lg">{t('Notifications')}</SheetTitle>
        ) : asPage ? (
          <h1 className="flex-1 text-xl">{t('Notifications')}</h1>
        ) : (
          <h2 className="flex-1 text-lg">{t('Notifications')}</h2>
        )}
        <Button
          variant="ghost"
          size="sm"
          disabled={!counts || counts.unreadCount === 0 || markAll.isPending}
          onClick={() => markAll.mutate()}
        >
          {t('Mark all as read')}
        </Button>
        <Button variant="ghost" size="icon-sm" asChild>
          <Link to={settingsTo} aria-label={t('Notification settings')} onClick={onNavigate}>
            <GearIcon size={18} />
          </Link>
        </Button>
      </div>
      <div className="px-5 pt-1.5 pb-2.5">
        <SegmentedControl<NotificationFilter>
          aria-label={t('Show')}
          value={filter}
          onValueChange={setFilter}
          options={[
            {
              value: 'needs_action',
              label: (
                <>
                  {t('Needs attention', { context: 'filter' })}{' '}
                  <span className="tabular-nums">
                    {formatNumber(counts?.needsActionCount ?? 0)}
                  </span>
                </>
              ),
            },
            { value: 'all', label: t('All') },
          ]}
        />
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto border-t border-border">
        {query.isPending ? (
          <div className="flex flex-col gap-3 p-5" aria-busy="true">
            <span className="sr-only">{t('Loading…')}</span>
            <Skeleton className="h-16" />
            <Skeleton className="h-16" />
            <Skeleton className="h-16" />
          </div>
        ) : query.isError ? (
          <div className="p-5">
            <ErrorState
              title={t("Notifications didn't load")}
              action={
                <Button size="sm" onClick={() => void query.refetch()}>
                  {t('Try again')}
                </Button>
              }
            />
          </div>
        ) : query.data.items.length === 0 ? (
          <div className="p-5">
            <EmptyState
              icon={<BellIcon />}
              title={filter === 'all' ? t('No notifications') : t('Nothing needs attention')}
            >
              {filter === 'all'
                ? t('News about syncs, sign-ins and the system shows up here.')
                : t("When an account needs sign-in or a sync fails, you'll see it here.")}
            </EmptyState>
          </div>
        ) : (
          <ul className="m-0 flex list-none flex-col p-0">
            {query.data.items.map((item) => (
              <NotificationItem key={item.id} item={item} onNavigate={onNavigate} />
            ))}
          </ul>
        )}
      </div>
      <p className="flex items-center gap-2 border-t border-border px-5 pt-3 pb-4 text-cap text-muted-foreground">
        <SendIcon size={16} />
        <span className="flex-1">
          {channels.length > 0
            ? t('Also sent to {channels}', { channels: formatList(channels.map((c) => c.name)) })
            : t('No outside channels turned on')}
        </span>
        <Link
          to={settingsTo}
          onClick={onNavigate}
          className="text-primary underline decoration-1 underline-offset-[3px]"
        >
          {t('Channels')}
        </Link>
      </p>
    </div>
  )
}

/** The bell: a popover panel on larger screens, a bottom sheet on phones. */
export function NotificationBell({
  className,
  iconSize = 20,
}: {
  className?: string
  iconSize?: 20 | 24
}) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const count = useNeedsActionCount()
  const [open, setOpen] = useState(false)
  const label =
    count > 0
      ? t('Notifications, {count} need attention', {
          defaultValue_one: 'Notifications, {count} needs attention',
          count,
        })
      : t('Notifications')
  const trigger = (
    <Button
      variant="on-glass"
      size="icon-glass"
      aria-label={label}
      className={cn('ni-host relative', className)}
    >
      <NavBellIcon size={iconSize} />
      {count > 0 ? (
        <Count aria-hidden="true" className="absolute top-[3px] right-px">
          {formatNumber(count)}
        </Count>
      ) : null}
    </Button>
  )

  if (desktop) {
    return (
      <Popover.Root open={open} onOpenChange={setOpen}>
        <Popover.Trigger asChild>{trigger}</Popover.Trigger>
        <Popover.Portal>
          <Popover.Content
            align="end"
            sideOffset={8}
            collisionPadding={16}
            aria-label={t('Notifications')}
            className="glass-thick z-50 flex h-[min(720px,calc(100dvh-96px))] w-[400px] max-w-[calc(100vw-32px)] flex-col overflow-hidden rounded-[22px] text-popover-foreground outline-none"
          >
            <NotificationPanel onNavigate={() => setOpen(false)} />
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>
    )
  }
  return (
    <Sheet open={open} onOpenChange={setOpen}>
      <SheetTrigger asChild>{trigger}</SheetTrigger>
      <SheetContent className="h-[92dvh]" aria-describedby={undefined}>
        <NotificationPanel onNavigate={() => setOpen(false)} inSheet />
      </SheetContent>
    </Sheet>
  )
}
