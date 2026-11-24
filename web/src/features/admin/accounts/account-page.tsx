import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation, useNavigate, useParams } from 'react-router'

import { BackupCard, ScheduleCard, SignInCard, SpaceCard, SyncModeCard, ViewersCard } from './cards'
import {
  AddViewerDialog,
  ChangeOwnerDialog,
  FiltersDialog,
  RemoveViewerDialog,
  ScheduleDialog,
  SelfGrantDialog,
  SyncModeDialog,
} from './dialogs'
import { SyncHistory } from './history'
import { useDialogs } from './hooks'
import { HeldNotice, StatusNotice } from './notices'
import { RemoveAccountDialog, TurnOffDialog } from './shared'
import { CurrentSyncCard } from './sync-card'
import { SettingsTab, ViewersTab } from './tabs'

import { useAccountDetail, useSyncControl, useUpdateAccount } from '@/api/accounts'
import { errorMessage, hasCode } from '@/api/errors'
import { useCurrentUser } from '@/api/queries'
import type { AccountDetail, UserSummary } from '@/api/types'
import {
  ChevronLeftIcon,
  ChevronRightIcon,
  IdCardIcon,
  KeyIcon,
  MoreIcon,
} from '@/components/icons/icons'
import { NotificationBell } from '@/components/shell/notification-center'
import { PageBody } from '@/components/shell/page'
import { usePageTitle } from '@/components/shell/page-title'
import { Alert } from '@/components/ui/alert'
import { PersonAvatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { StatusPill } from '@/components/ui/status'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { toast } from '@/components/ui/toast'
import { formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'

const tabs = ['overview', 'history', 'viewers', 'settings'] as const
type Tab = (typeof tabs)[number]

type DialogName = 'schedule' | 'mode' | 'filters' | 'viewer' | 'self' | 'owner' | 'off' | 'remove'

/** Where "back" goes: the administration's list, or Me for owners and viewers. */
function useBack(): { to: string; label: string } {
  const { t } = useTranslation()
  const location = useLocation()
  return location.pathname.startsWith('/admin/')
    ? { to: '/admin/accounts', label: t('iCloud accounts') }
    : { to: '/me', label: t('Me') }
}

type OpenDialog = (name: DialogName, from?: HTMLElement | null) => void

function HeaderActions({ account, onDialog }: { account: AccountDetail; onDialog: OpenDialog }) {
  const { t } = useTranslation()
  const more = useRef<HTMLButtonElement>(null)
  const desktop = useIsDesktop()
  const user = useCurrentUser()
  const control = useSyncControl(account.id)
  const update = useUpdateAccount(account.id)
  const admin = user.role === 'admin' || user.role === 'super_admin'
  const canStart =
    account.canManage &&
    !account.sync &&
    (account.status === 'ok' || account.status === 'new' || account.status === 'error')
  const canSignIn = account.canManage && account.status !== 'disabled'
  const menu = canStart || admin
  return (
    <div className="flex flex-wrap items-center gap-2">
      {canSignIn ? (
        <Button
          variant={account.status === 'needs_reauth' ? 'primary' : 'secondary'}
          asChild
          className="max-md:h-11"
        >
          <Link to={`/accounts/${encodeURIComponent(account.id)}/verify`}>
            <KeyIcon />
            {t('Sign in again')}
          </Link>
        </Button>
      ) : null}
      {menu ? (
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button
              ref={more}
              variant="ghost"
              size={desktop ? 'icon' : 'touch'}
              aria-label={t('More actions')}
            >
              <MoreIcon />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            {canStart ? (
              <DropdownMenuItem
                disabled={control.isPending}
                onSelect={() =>
                  control.mutate('start', {
                    onSuccess: () =>
                      toast({ title: t('{name} is syncing.', { name: account.name }) }),
                  })
                }
              >
                {t('Sync now')}
              </DropdownMenuItem>
            ) : null}
            {admin ? (
              <>
                {canStart ? <DropdownMenuSeparator /> : null}
                {account.status === 'disabled' ? (
                  <DropdownMenuItem
                    disabled={update.isPending}
                    onSelect={() =>
                      update.mutate(
                        { enabled: true },
                        {
                          onSuccess: () =>
                            toast({ title: t('{name} is turned on.', { name: account.name }) }),
                        },
                      )
                    }
                  >
                    {t('Turn on')}
                  </DropdownMenuItem>
                ) : (
                  <DropdownMenuItem onSelect={() => onDialog('off', more.current)}>
                    {t('Turn off…')}
                  </DropdownMenuItem>
                )}
                <DropdownMenuItem
                  className="text-st-err"
                  onSelect={() => onDialog('remove', more.current)}
                >
                  {t('Remove…')}
                </DropdownMenuItem>
              </>
            ) : null}
          </DropdownMenuContent>
        </DropdownMenu>
      ) : null}
      {desktop ? <NotificationBell /> : null}
      {control.isError || update.isError ? (
        <p role="alert" className="w-full text-sm text-st-err">
          {errorMessage(t, control.error ?? update.error)}
        </p>
      ) : null}
    </div>
  )
}

function Header({ account, onDialog }: { account: AccountDetail; onDialog: OpenDialog }) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const back = useBack()
  return (
    <>
      {desktop ? (
        <nav
          aria-label={t('Breadcrumb')}
          className="flex items-center gap-1.5 text-sm text-muted-foreground"
        >
          <Link to={back.to} className="text-primary underline underline-offset-[3px]">
            {back.label}
          </Link>
          <ChevronRightIcon size={16} />
          <span aria-current="page">{account.name}</span>
        </nav>
      ) : (
        <div className="-mx-3 -mt-1.5 -mb-3 flex items-center">
          <Button variant="ghost" asChild className="h-11 gap-0.5 pr-3 pl-1.5">
            <Link to={back.to}>
              <ChevronLeftIcon size={24} />
              {back.label}
            </Link>
          </Button>
        </div>
      )}
      <div className="flex flex-wrap items-center gap-4">
        <PersonAvatar size="lg" person={account.owner} />
        <div className="min-w-0 flex-[1_1_280px]">
          <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
            <h1 className="text-xl break-words">{account.name}</h1>
            <StatusPill status={account.status} size="lg" />
          </div>
          <p className="text-sm break-words text-muted-foreground tabular-nums">
            {account.owner
              ? t('{appleId}, {n} items, owner {owner}', {
                  appleId: account.appleId,
                  n: formatNumber(account.itemCount),
                  count: account.itemCount,
                  owner: account.owner.displayName,
                  defaultValue_one: '{appleId}, {n} item, owner {owner}',
                })
              : t('{appleId}, {n} items, no owner', {
                  appleId: account.appleId,
                  n: formatNumber(account.itemCount),
                  count: account.itemCount,
                  defaultValue_one: '{appleId}, {n} item, no owner',
                })}
          </p>
        </div>
        <HeaderActions account={account} onDialog={onDialog} />
      </div>
    </>
  )
}

function Overview({
  account,
  onDialog,
  onShowHistory,
}: {
  account: AccountDetail
  onDialog: OpenDialog
  onShowHistory: () => void
}) {
  const desktop = useIsDesktop()
  const manage = account.canManage
  return (
    <div className="flex flex-col gap-6">
      {account.held ? <HeldNotice account={account} held={account.held} /> : null}
      <StatusNotice account={account} />
      <div className="flex flex-wrap items-start gap-6">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-6">
          <CurrentSyncCard account={account} />
          <SyncHistory
            account={account}
            limit={desktop ? 5 : 3}
            onShowAll={onShowHistory}
            hideWhenEmpty
          />
        </div>
        <div className="flex min-w-0 flex-[1_1_320px] flex-col gap-4">
          <ScheduleCard
            account={account}
            onChange={manage ? () => onDialog('schedule') : undefined}
          />
          <SyncModeCard account={account} onChange={manage ? () => onDialog('mode') : undefined} />
          <SpaceCard account={account} />
          <SignInCard account={account} />
          <ViewersCard account={account} onAdd={manage ? () => onDialog('viewer') : undefined} />
          <BackupCard account={account} />
        </div>
      </div>
    </div>
  )
}

function Loaded({ account }: { account: AccountDetail }) {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const admin = user.role === 'admin' || user.role === 'super_admin'
  const location = useLocation()
  const navigate = useNavigate()
  const back = useBack()
  const dialogs = useDialogs<DialogName>()
  const { opening } = dialogs
  const [removing, setRemoving] = useState<UserSummary | null>(null)
  const hash = location.hash.slice(1)
  const tab: Tab = tabs.includes(hash as Tab) ? (hash as Tab) : 'overview'
  const setTab = (next: string) =>
    void navigate(
      {
        pathname: location.pathname,
        search: location.search,
        hash: next === 'overview' ? '' : `#${next}`,
      },
      { replace: true },
    )
  const openDialog = dialogs.open
  const dialogProps = (name: DialogName) => ({ account, ...dialogs.props(name) })
  const manage = account.canManage
  return (
    <>
      <Header account={account} onDialog={openDialog} />
      <Tabs value={tab} onValueChange={setTab} className="flex flex-col">
        <TabsList aria-label={t('Account details')}>
          <TabsTrigger value="overview">{t('Overview', { context: 'account' })}</TabsTrigger>
          <TabsTrigger value="history">{t('Sync history')}</TabsTrigger>
          <TabsTrigger value="viewers">{t('Who can see it')}</TabsTrigger>
          <TabsTrigger value="settings">{t('Settings')}</TabsTrigger>
        </TabsList>
        <TabsContent value="overview" className="pt-5">
          <Overview
            account={account}
            onDialog={openDialog}
            onShowHistory={() => setTab('history')}
          />
        </TabsContent>
        <TabsContent value="history" className="pt-5">
          <SyncHistory account={account} />
        </TabsContent>
        <TabsContent value="viewers" className="pt-5">
          <ViewersTab
            account={account}
            onAdd={() => openDialog('viewer')}
            onRemove={(viewer) => {
              setRemoving(viewer)
            }}
            onSelfGrant={() => openDialog('self')}
            onChangeOwner={admin ? () => openDialog('owner') : undefined}
          />
        </TabsContent>
        <TabsContent value="settings" className="pt-5">
          <SettingsTab
            account={account}
            onSchedule={manage ? () => openDialog('schedule') : undefined}
            onMode={manage ? () => openDialog('mode') : undefined}
            onFilters={manage ? () => openDialog('filters') : undefined}
            onRemoved={() => void navigate(back.to)}
          />
        </TabsContent>
      </Tabs>
      <ScheduleDialog key={`schedule-${opening}`} {...dialogProps('schedule')} />
      <SyncModeDialog key={`mode-${opening}`} {...dialogProps('mode')} />
      <FiltersDialog key={`filters-${opening}`} {...dialogProps('filters')} />
      <AddViewerDialog key={`viewer-${opening}`} {...dialogProps('viewer')} />
      <SelfGrantDialog {...dialogProps('self')} />
      {admin ? <ChangeOwnerDialog key={`owner-${opening}`} {...dialogProps('owner')} /> : null}
      <TurnOffDialog {...dialogProps('off')} />
      <RemoveAccountDialog
        {...dialogProps('remove')}
        backupPath={account.backupFolder.path}
        onRemoved={() => void navigate(back.to)}
      />
      <RemoveViewerDialog
        account={account}
        viewer={removing}
        onOpenChange={(open) => {
          if (open) return
          setRemoving(null)
        }}
      />
    </>
  )
}

/**
 * One iCloud account: its current sync, history, settings and who can see it.
 * Administrators reach it from Administration; owners and viewers from Me
 * (viewers read only).
 */
export function Component() {
  const { t } = useTranslation()
  const { id = '' } = useParams()
  const back = useBack()
  const detail = useAccountDetail(id)
  usePageTitle(detail.data?.name ?? t('iCloud account'))
  return (
    <PageBody className="md:gap-5 md:pt-6">
      {detail.isPending ? (
        <>
          <Skeleton className="h-5 w-48" />
          <Skeleton className="h-16 w-full max-w-[520px] rounded-xl" />
          <Skeleton className="h-96 rounded-xl" />
        </>
      ) : detail.isError ? (
        hasCode(detail.error, 'not_found') ? (
          <EmptyState
            as="h1"
            icon={<IdCardIcon />}
            title={t('This iCloud account was not found')}
            className="py-12"
            action={
              <Button size="sm" asChild>
                <Link to={back.to}>{back.label}</Link>
              </Button>
            }
          >
            {t("It may have been removed, or you can't see it.")}
          </EmptyState>
        ) : (
          <ErrorState
            as="h1"
            title={t("The iCloud account couldn't be loaded")}
            action={
              <Button size="sm" onClick={() => void detail.refetch()}>
                {t('Try again')}
              </Button>
            }
          >
            {errorMessage(t, detail.error)}
          </ErrorState>
        )
      ) : (
        <Loaded account={detail.data} />
      )}
      {detail.isRefetchError ? (
        <Alert tone="err" role="alert">
          <span>{errorMessage(t, detail.error)}</span>
        </Alert>
      ) : null}
    </PageBody>
  )
}
