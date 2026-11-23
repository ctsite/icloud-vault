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
  AlertCircleIcon,
  BellIcon,
  CheckIcon,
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
import i18n from '@/i18n'
import { dynamicT, type DynamicT } from '@/i18n/dynamic'
import { formatBytes, formatDay, formatList, formatNumber, formatWhen } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

const toneBySeverity: Record<Notification['severity'], Tone> = {
  info: 'sync',
  success: 'ok',
  warning: 'warn',
  error: 'err',
}

const iconByKind: Record<string, ReactNode> = {
  'account.needs_reauth': <KeyIcon size={18} />,
  'account.deletions_held': <PauseCircleIcon size={18} />,
  'sync.failed': <AlertCircleIcon size={18} />,
  'sync.completed': <CheckIcon size={18} />,
  'sync.started': <SyncIcon size={18} />,
  'tls.expiring': <ShieldIcon size={18} />,
  'update.available': <UpgradeIcon size={18} />,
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

/** The wording of a notification, from its kind and parameters. */
export function notificationText(t: DynamicT, item: Notification): { title: string; body: string } {
  const known = i18n.exists(`notifications.kind.${item.kind}.title`)
  const base = known ? `notifications.kind.${item.kind}` : 'notifications.kind.unknown'
  const params: Record<string, unknown> = { account: item.account?.name ?? '', ...item.params }
  if (typeof item.params.freeBytes === 'number') params.free = formatBytes(item.params.freeBytes)
  if (typeof item.params.expiresAt === 'string') params.date = formatDay(item.params.expiresAt)
  for (const key of ['added', 'updated', 'failures']) {
    const value = item.params[key]
    if (typeof value === 'number') params[key] = formatNumber(value)
  }
  const reason = item.params.reason
  const bodyKey =
    typeof reason === 'string' && i18n.exists(`${base}.body_${reason}`)
      ? `${base}.body_${reason}`
      : `${base}.body`
  return { title: t(`${base}.title`, params), body: known ? t(bodyKey, params) : '' }
}

function isAdmin(role: Role): boolean {
  return role === 'admin' || role === 'super_admin'
}

/** Where a notification's action goes, and what the button says; null when there is none. */
export function notificationAction(
  link: NotificationLink | null,
  role: Role,
): { to: string; labelKey: string } | null {
  if (!link) return null
  switch (link.kind) {
    case 'account':
      return {
        to: isAdmin(role) ? '/admin/accounts' : '/me',
        labelKey: 'notifications.action.account',
      }
    case 'system':
      return isAdmin(role)
        ? { to: '/admin/system', labelKey: `notifications.action.${link.section}` }
        : null
    case 'about':
      return isAdmin(role) ? { to: '/admin/about', labelKey: 'notifications.action.about' } : null
  }
}

function NotificationItem({ item, onNavigate }: { item: Notification; onNavigate: () => void }) {
  const { t: typedT } = useTranslation()
  const t = dynamicT(typedT)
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
        {iconByKind[item.kind] ?? iconBySeverity[item.severity]}
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <div className="flex items-baseline gap-2">
          <p className="flex-1 text-sm font-semibold">{title}</p>
          {unread ? (
            <>
              <Dot className="self-center bg-primary" aria-hidden="true" />
              <span className="sr-only">{t('notifications.unread')}</span>
            </>
          ) : null}
        </div>
        {body ? <p className="text-cap text-muted-foreground">{body}</p> : null}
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
              {t(action.labelKey)}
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
}: {
  onNavigate: () => void
  /** In a sheet the heading is also the sheet's accessible title. */
  inSheet?: boolean
}) {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const [filter, setFilter] = useState<NotificationFilter>('all')
  const query = useNotifications(filter)
  const counts = useNotifications('all').data
  const markAll = useMarkAllRead()
  const channels = useChannels().data?.items.filter((c) => c.enabled) ?? []
  const settingsTo = isAdmin(user.role) ? '/admin/system' : '/me'

  return (
    <div className="flex max-h-full min-h-0 flex-col">
      <div className="flex items-center gap-1 pt-3.5 pr-2.5 pb-1.5 pl-5">
        {inSheet ? (
          <SheetTitle className="flex-1 text-lg">{t('notifications.title')}</SheetTitle>
        ) : (
          <h2 className="flex-1 text-lg">{t('notifications.title')}</h2>
        )}
        <Button
          variant="ghost"
          size="sm"
          disabled={!counts || counts.unreadCount === 0 || markAll.isPending}
          onClick={() => markAll.mutate()}
        >
          {t('notifications.markAllRead')}
        </Button>
        <Button variant="ghost" size="icon-sm" asChild>
          <Link to={settingsTo} aria-label={t('notifications.settings')} onClick={onNavigate}>
            <GearIcon size={18} />
          </Link>
        </Button>
      </div>
      <div className="px-5 pt-1.5 pb-2.5">
        <SegmentedControl<NotificationFilter>
          aria-label={t('notifications.show')}
          value={filter}
          onValueChange={setFilter}
          options={[
            {
              value: 'needs_action',
              label: (
                <>
                  {t('notifications.needsAction')}{' '}
                  <span className="tabular-nums">
                    {formatNumber(counts?.needsActionCount ?? 0)}
                  </span>
                </>
              ),
            },
            { value: 'all', label: t('notifications.all') },
          ]}
        />
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto border-t border-border">
        {query.isPending ? (
          <div className="flex flex-col gap-3 p-5" aria-busy="true">
            <span className="sr-only">{t('app.loading')}</span>
            <Skeleton className="h-16" />
            <Skeleton className="h-16" />
            <Skeleton className="h-16" />
          </div>
        ) : query.isError ? (
          <div className="p-5">
            <ErrorState
              title={t('notifications.loadFailed')}
              action={
                <Button size="sm" onClick={() => void query.refetch()}>
                  {t('common.retry')}
                </Button>
              }
            />
          </div>
        ) : query.data.items.length === 0 ? (
          <div className="p-5">
            <EmptyState
              icon={<BellIcon />}
              title={t(filter === 'all' ? 'notifications.emptyAll' : 'notifications.emptyAction')}
            >
              {t(filter === 'all' ? 'notifications.emptyAllBody' : 'notifications.emptyActionBody')}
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
            ? t('notifications.alsoSentTo', { channels: formatList(channels.map((c) => c.name)) })
            : t('notifications.noChannels')}
        </span>
        <Link
          to={settingsTo}
          onClick={onNavigate}
          className="text-primary underline decoration-1 underline-offset-[3px]"
        >
          {t('notifications.channelsLink')}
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
  const label = count > 0 ? t('shell.bellWithCount', { count }) : t('shell.bell')
  const trigger = (
    <Button
      variant="ghost"
      size={desktop ? 'icon' : 'touch'}
      aria-label={label}
      className={cn('ni-host relative', className)}
    >
      <NavBellIcon size={iconSize} />
      {count > 0 ? (
        <Count
          aria-hidden="true"
          className={cn('absolute', desktop ? 'top-0 -right-0.5' : 'top-1 right-0.5')}
        >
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
            aria-label={t('notifications.title')}
            className="z-50 flex h-[min(720px,calc(100dvh-96px))] w-[400px] max-w-[calc(100vw-32px)] flex-col overflow-hidden rounded-xl border border-border bg-popover text-popover-foreground shadow-e2 outline-none"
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
