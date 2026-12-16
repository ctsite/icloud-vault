import { useId, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, Navigate, useLocation, useNavigate, useParams } from 'react-router'

import { BackupCard, ScheduleCard, SignInCard, SpaceCard, SyncModeCard } from './cards'
import {
  AddViewerDialog,
  ChangeOwnerDialog,
  FiltersDialog,
  RemoveViewerDialog,
  ScheduleDialog,
  SyncModeDialog,
} from './dialogs'
import { SyncHistory } from './history'
import { useDialogs } from './hooks'
import { SharedAlbumsCard, SharedHeldNotice } from './shared-albums'
import { HeldNotice, StatusNotice } from './notices'
import { RemoveAccountDialog, TurnOffDialog } from './shared'
import { CurrentSyncCard } from './sync-card'
import { FiltersCard, NameCard, TurnOffAndRemove, VersionsCard, ViewersTab } from './tabs'

import { HealthCard } from '@/features/backup-health/health-card'
import { FilesTab } from '@/features/files/account-tab'

import { useAccountDetail, useSyncControl, useUpdateAccount } from '@/api/accounts'
import { errorMessage, hasCode } from '@/api/errors'
import { useCurrentUser } from '@/api/queries'
import type { AccountDetail, UserSummary } from '@/api/types'
import { paths, type AccountTab } from '@/app/paths'
import {
  ChevronLeftIcon,
  ChevronRightIcon,
  EyeOffIcon,
  IdCardIcon,
  KeyIcon,
  MoreIcon,
} from '@/components/icons/icons'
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
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { toast } from '@/components/ui/toast'
import { formatBytes, formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'
import { AccountPill } from './account-pill'
import { FolderMoveNotice } from './folder-move'
import { foldersBusy } from './text'

/** The account's tabs, each at its own address (paths.account). */
const allTabs: readonly AccountTab[] = ['overview', 'photos', 'files', 'access', 'sign-in']
type Tab = AccountTab

/**
 * Files is there for those who see the account's files and for those who
 * may set them up (the owner and administrators, who may turn the backup on).
 */
function hasFilesTab(account: AccountDetail): boolean {
  return account.files != null || account.canManage
}

/** The tabs before this layout, by their old `#hash`. */
const oldHashes: Record<string, Tab> = {
  history: 'overview',
  viewers: 'access',
  settings: 'photos',
}

type DialogName = 'schedule' | 'mode' | 'filters' | 'viewer' | 'owner' | 'off' | 'remove'

/** Where "back" goes: the list of iCloud accounts. */
function useBack(): { to: string; label: string } {
  const { t } = useTranslation()
  return { to: paths.accounts, label: t('iCloud accounts') }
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
    // Moving folders: it syncs again by itself once they are in place.
    !foldersBusy(account) &&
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
            <AccountPill account={account} size="lg" />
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

/**
 * The account in figures: its photos and videos, those kept only here, and
 * the iCloud space they freed. (Its files join them once Files exists.)
 */
function Figures({ account }: { account: AccountDetail }) {
  const { t } = useTranslation()
  const figure = (value: string, label: string, className?: string, tone?: 'primary') => (
    <div className={cn('flex min-w-0 flex-col gap-1 px-5 py-4', className)}>
      <dd
        className={cn(
          'order-1 m-0 text-figure font-bold tabular-nums',
          tone === 'primary' && 'text-primary',
        )}
      >
        {value}
      </dd>
      <dt className="order-2 text-cap text-muted-foreground">{label}</dt>
    </div>
  )
  return (
    <section aria-label={t('{account} in figures', { account: account.name })}>
      <dl className="m-0 grid h-full grid-cols-2 overflow-hidden rounded-2xl border border-border bg-card [&>div]:border-border">
        {figure(
          t('{n} items', {
            count: account.itemCount,
            n: formatNumber(account.itemCount),
            defaultValue_one: '{n} item',
          }),
          t('Photos and videos'),
          account.files ? 'border-r border-b' : 'col-span-2 border-b',
        )}
        {account.files
          ? // The backup of iCloud Drive, for those who see its files.
            figure(
              account.files.enabled || account.files.fileCount > 0
                ? formatNumber(account.files.fileCount)
                : '—',
              account.files.enabled || account.files.fileCount > 0
                ? t('Files')
                : t('Files: not backed up'),
              'border-b',
            )
          : null}
        {figure(formatNumber(account.vault.onlyInVaultCount), t('Kept only here'), 'border-r')}
        {figure(formatBytes(account.vault.freedBytes), t('Freed in iCloud'), undefined, 'primary')}
      </dl>
    </section>
  )
}

/** An administrator who manages the account without seeing it (not its owner or a viewer). */
function ManagedNotice({ account }: { account: AccountDetail }) {
  const { t } = useTranslation()
  return (
    <section
      aria-labelledby="account-managed"
      className="flex flex-wrap items-start gap-3 rounded-2xl bg-muted px-5 py-4"
    >
      <EyeOffIcon className="mt-0.5 shrink-0 text-muted-foreground" />
      <div className="flex min-w-0 flex-[1_1_360px] flex-col gap-1 text-sm">
        <h2 id="account-managed" className="text-md">
          {t("You manage this account but don't see what's in it")}
        </h2>
        <p>
          {t(
            "You aren't its owner or a viewer. These pages show its status and figures, not photos, file names, folder names or album names, and its content doesn't show in the timeline, albums, search or files.",
          )}
        </p>
        <p className="text-muted-foreground">
          {account.owner
            ? t(
                "To see what's in it, the owner {owner} or another administrator adds you as a viewer; nobody adds themself.",
                { owner: account.owner.displayName },
              )
            : t(
                "To see what's in it, another administrator adds you as a viewer; nobody adds themself.",
              )}
        </p>
      </div>
      <Button variant="ghost" size="sm" asChild className="shrink-0">
        <Link to={paths.account(account.id, 'access')}>
          {t('Who can see it')}
          <ChevronRightIcon size={16} />
        </Link>
      </Button>
    </section>
  )
}

function Overview({
  account,
  showAll,
  onShowHistory,
}: {
  account: AccountDetail
  /** Every run of the history, not only the latest. */
  showAll: boolean
  onShowHistory: () => void
}) {
  const desktop = useIsDesktop()
  const syncId = useId()
  return (
    <div className="flex flex-col gap-6">
      {account.access === 'none' ? <ManagedNotice account={account} /> : null}
      <FolderMoveNotice account={account} />
      {account.held ? <HeldNotice account={account} held={account.held} /> : null}
      {account.sharedAlbums.held.map((held) => (
        <SharedHeldNotice key={held.id} account={account} held={held} />
      ))}
      <StatusNotice account={account} />
      <div className="grid gap-4 min-[1100px]:grid-cols-[minmax(0,1fr)_minmax(0,0.72fr)]">
        <CurrentSyncCard account={account} headingId={syncId} />
        <Figures account={account} />
      </div>
      <HealthCard account={account} syncHeadingId={syncId} />
      <SyncHistory
        account={account}
        limit={showAll ? undefined : desktop ? 5 : 3}
        onShowAll={showAll ? undefined : onShowHistory}
        hideWhenEmpty
      />
    </div>
  )
}

function Loaded({ account }: { account: AccountDetail }) {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const admin = user.role === 'admin' || user.role === 'super_admin'
  const navigate = useNavigate()
  const back = useBack()
  const dialogs = useDialogs<DialogName>()
  const { opening } = dialogs
  const [removing, setRemoving] = useState<UserSummary | null>(null)
  const [allHistory, setAllHistory] = useState(false)
  const params = useParams()
  const tabs = allTabs.filter((tab) => tab !== 'files' || hasFilesTab(account))
  const tab: Tab = tabs.includes(params.tab as Tab) ? (params.tab as Tab) : 'overview'
  const setTab = (next: string) =>
    void navigate({ pathname: paths.account(account.id, next as Tab) }, { replace: true })
  const openDialog = dialogs.open
  const dialogProps = (name: DialogName) => ({ account, ...dialogs.props(name) })
  const manage = account.canManage
  return (
    <>
      <Header account={account} onDialog={openDialog} />
      <Tabs value={tab} onValueChange={setTab} className="flex flex-col">
        <TabsList aria-label={t('Account details')}>
          <TabsTrigger value="overview">{t('Overview', { context: 'account' })}</TabsTrigger>
          <TabsTrigger value="photos">{t('Photos', { context: 'account' })}</TabsTrigger>
          {hasFilesTab(account) ? <TabsTrigger value="files">{t('Files')}</TabsTrigger> : null}
          <TabsTrigger value="access">{t('Who can see it')}</TabsTrigger>
          <TabsTrigger value="sign-in">{t('Sign-in and schedule')}</TabsTrigger>
        </TabsList>
        <TabsContent value="overview" className="pt-5">
          <Overview
            account={account}
            showAll={allHistory}
            onShowHistory={() => setAllHistory(true)}
          />
        </TabsContent>
        <TabsContent value="photos" className="pt-5">
          <div className="flex max-w-[880px] flex-col gap-4">
            <NameCard key={account.name} account={account} />
            <SyncModeCard
              account={account}
              onChange={manage ? () => openDialog('mode') : undefined}
            />
            <VersionsCard account={account} />
            <FiltersCard
              account={account}
              onChange={manage ? () => openDialog('filters') : undefined}
            />
            <BackupCard account={account} />
            <SpaceCard account={account} />
            <SharedAlbumsCard account={account} />
          </div>
        </TabsContent>
        {hasFilesTab(account) ? (
          <TabsContent value="files" className="pt-5">
            <FilesTab account={account} />
          </TabsContent>
        ) : null}
        <TabsContent value="access" className="pt-5">
          <ViewersTab
            account={account}
            onAdd={() => openDialog('viewer')}
            onRemove={(viewer) => {
              setRemoving(viewer)
            }}
            onChangeOwner={admin ? () => openDialog('owner') : undefined}
          />
        </TabsContent>
        <TabsContent value="sign-in" className="pt-5">
          <div className="flex max-w-[880px] flex-col gap-4">
            <SignInCard account={account} />
            <ScheduleCard
              account={account}
              onChange={manage ? () => openDialog('schedule') : undefined}
            />
            <TurnOffAndRemove account={account} onRemoved={() => void navigate(back.to)} />
          </div>
        </TabsContent>
      </Tabs>
      <ScheduleDialog key={`schedule-${opening}`} {...dialogProps('schedule')} />
      <SyncModeDialog key={`mode-${opening}`} {...dialogProps('mode')} />
      <FiltersDialog key={`filters-${opening}`} {...dialogProps('filters')} />
      <AddViewerDialog key={`viewer-${opening}`} {...dialogProps('viewer')} />
      {admin ? <ChangeOwnerDialog key={`owner-${opening}`} {...dialogProps('owner')} /> : null}
      <TurnOffDialog {...dialogProps('off')} />
      <RemoveAccountDialog
        {...dialogProps('remove')}
        backupPath={account.folder.path ?? account.backupFolder.path}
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
  const { id = '', tab } = useParams()
  const location = useLocation()
  const back = useBack()
  const detail = useAccountDetail(id)
  usePageTitle(detail.data?.name ?? t('iCloud account'))
  const old = oldHashes[location.hash.slice(1)]
  if (old) return <Navigate to={paths.account(id, old)} replace />
  const known =
    allTabs.includes(tab as Tab) && (tab !== 'files' || !detail.data || hasFilesTab(detail.data))
  if (tab !== undefined && !known) {
    return <Navigate to={paths.account(id)} replace />
  }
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
