import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { ChangePasswordDialog } from './change-password-dialog'
import { LanguageDialog } from './language-dialog'
import { TotpDialog } from './totp-dialog'

import {
  useAccounts,
  useAttention,
  useChannels,
  useCurrentUser,
  useSignOut,
  useSuperAdministrator,
  useUpdateChannel,
  useVaultSummary,
} from '@/api/queries'
import type { AccountSummary, ThemePreference } from '@/api/types'
import { languageFor, useSetTheme } from '@/app/preferences'
import {
  ChevronRightIcon,
  EyeIcon,
  FreeSpaceIcon,
  GaugeIcon,
  HistoryIcon,
  IdCardIcon,
  PlusIcon,
  TrashIcon,
} from '@/components/icons/icons'
import { PageBody, PageHeader } from '@/components/shell/page'
import { Avatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { Row, RowButton, RowLink } from '@/components/ui/row-link'
import { SegmentedControl } from '@/components/ui/segmented'
import { EmptyState, Skeleton } from '@/components/ui/states'
import { Dot, Pill, StatusPill } from '@/components/ui/status'
import { Switch } from '@/components/ui/switch'
import { resources } from '@/i18n'
import { dynamicT } from '@/i18n/dynamic'
import { formatBytes, formatDay, formatNumber, formatWhen } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { useThemePreference } from '@/lib/theme'
import { cn } from '@/lib/utils'

function Section({
  id,
  title,
  children,
  className,
}: {
  id: string
  title: string
  children: ReactNode
  className?: string
}) {
  return (
    <section aria-labelledby={id} className={cn('flex flex-col gap-2.5', className)}>
      <h2 id={id} className="px-1 text-sm font-semibold text-muted-foreground">
        {title}
      </h2>
      {children}
    </section>
  )
}

function listCard(children: ReactNode) {
  return <div className="overflow-hidden rounded-xl border border-border bg-card">{children}</div>
}

/** Administrators reach the administration pages from here on phones. */
function AdminEntry() {
  const { t } = useTranslation()
  const attention = useAttention().data
  const needing = attention?.accounts.length ?? 0
  const update = attention?.update?.version
  const parts = [
    needing > 0 ? t('me.admin.accounts', { count: needing }) : null,
    update ? t('me.admin.update', { version: update }) : null,
  ].filter((part): part is string => !!part)
  return (
    <Link
      to="/admin"
      className="flex min-h-[60px] items-center gap-3.5 rounded-xl border border-border bg-card px-3.5 py-2.5 hover:bg-muted"
    >
      <span className="grid size-9 place-items-center rounded-[10px] bg-primary-soft text-primary-soft-foreground">
        <GaugeIcon />
      </span>
      <span className="flex flex-1 flex-col">
        <span className="font-semibold">{t('me.admin.title')}</span>
        <span className="text-cap text-muted-foreground">
          {parts.length > 0 ? parts.join(t('common.clauseSeparator')) : t('me.admin.allGood')}
        </span>
      </span>
      {update ? (
        <>
          <Dot className="bg-primary" aria-hidden="true" />
          <span className="sr-only">{t('nav.updateAvailable')}</span>
        </>
      ) : null}
      <ChevronRightIcon className="text-faint-foreground" />
    </Link>
  )
}

function accountLine(t: ReturnType<typeof dynamicT>, account: AccountSummary): string {
  const items = formatNumber(account.itemCount)
  const date = account.statusSince ? formatDay(account.statusSince) : ''
  const when = account.lastSuccessAt ? formatWhen(account.lastSuccessAt) : ''
  return t(`me.accounts.since_${account.status}`, { items, date, when })
}

function MyAccountCard({ account }: { account: AccountSummary }) {
  const { t: typed } = useTranslation()
  const t = dynamicT(typed)
  const user = useCurrentUser()
  const superAdmin = useSuperAdministrator()
  const desktop = useIsDesktop()
  const viewers = account.viewers.map((viewer) => viewer.displayName)
  return (
    <div className="flex flex-col gap-3.5 rounded-xl border border-border bg-card p-4">
      <div className="flex items-center gap-3">
        <Avatar name={account.owner.displayName} colorIndex={account.owner.avatarColor} />
        <div className="min-w-0 flex-1">
          <p className="font-semibold">{account.name}</p>
          <p className="truncate text-cap text-muted-foreground">{account.appleId}</p>
        </div>
      </div>
      <div className="flex flex-col gap-1">
        <span>
          <StatusPill status={account.status} />
        </span>
        <p className="text-sm text-muted-foreground tabular-nums">{accountLine(t, account)}</p>
      </div>
      {account.status === 'needs_reauth' ? (
        <Button
          variant="primary"
          size={desktop ? 'default' : 'lg'}
          block={!desktop}
          asChild
          className="self-start"
        >
          <Link to={`/me/link-account?account=${encodeURIComponent(account.id)}`}>
            {t('me.accounts.reauth')}
          </Link>
        </Button>
      ) : null}
      <hr className="m-0 h-px border-0 bg-border" />
      <div className="flex flex-col gap-2">
        <p className="text-sm">
          <span className="text-muted-foreground">{t('me.accounts.viewers')}</span>
          {viewers.length > 0 ? viewers.join(t('common.listSeparator')) : t('common.none')}
        </p>
        {superAdmin && superAdmin.id !== user.id ? (
          <p className="flex items-start gap-2 text-sm">
            <EyeIcon size={18} className="mt-0.5 text-muted-foreground" />
            <span>{t('me.accounts.superAdminSees', { name: superAdmin.displayName })}</span>
          </p>
        ) : null}
      </div>
      <Button asChild block={!desktop} className={cn('self-start', !desktop && 'h-11')}>
        <Link to={`/me/link-account?viewers=${encodeURIComponent(account.id)}`}>
          {t('me.accounts.manageViewers')}
        </Link>
      </Button>
    </div>
  )
}

function MyAccounts() {
  const { t } = useTranslation()
  const accounts = useAccounts()
  const user = useCurrentUser()
  const mine = accounts.data?.items.filter((a) => a.owner.id === user.id) ?? []
  return (
    <Section id="me-accounts" title={t('me.accounts.title')}>
      {accounts.isPending ? (
        <Skeleton className="h-40 rounded-xl" />
      ) : mine.length === 0 ? (
        <EmptyState icon={<IdCardIcon />} title={t('me.accounts.empty')}>
          {t('me.accounts.emptyBody')}
        </EmptyState>
      ) : (
        mine.map((account) => <MyAccountCard key={account.id} account={account} />)
      )}
      <Button variant="ghost" block asChild className="h-12 text-primary">
        <Link to="/me/link-account">
          <PlusIcon />
          {mine.length === 0 ? t('me.accounts.link') : t('me.accounts.linkAnother')}
        </Link>
      </Button>
    </Section>
  )
}

function Vault() {
  const { t } = useTranslation()
  const vault = useVaultSummary().data
  return (
    <Section id="me-vault" title={t('me.vault.title')}>
      {listCard(
        <>
          <div className="grid grid-cols-2 gap-3 p-4">
            <div>
              <p className="text-[24px] leading-[30px] font-semibold text-primary tabular-nums">
                {vault ? formatBytes(vault.freedBytes) : '—'}
              </p>
              <p className="text-cap text-muted-foreground">{t('me.vault.freed')}</p>
            </div>
            <div>
              <p className="text-[24px] leading-[30px] font-semibold tabular-nums">
                {vault
                  ? t('me.vault.photos', {
                      count: vault.onlyInVaultCount,
                      n: formatNumber(vault.onlyInVaultCount),
                    })
                  : '—'}
              </p>
              <p className="text-cap text-muted-foreground">{t('me.vault.onlyHere')}</p>
            </div>
          </div>
          <RowLink to="/free-space" className="border-t border-border">
            <FreeSpaceIcon className="text-primary" />
            <span className="flex-1">{t('me.vault.free')}</span>
          </RowLink>
          <RowLink to="/albums/from-icloud">
            <HistoryIcon className="text-muted-foreground" />
            <span className="flex-1">{t('me.vault.fromIcloud')}</span>
          </RowLink>
          <RowLink
            to="/albums/trash"
            trailing={
              vault && vault.trashCount > 0 ? (
                <span className="text-cap text-muted-foreground tabular-nums">
                  {t('me.vault.items', {
                    count: vault.trashCount,
                    n: formatNumber(vault.trashCount),
                  })}
                </span>
              ) : undefined
            }
          >
            <TrashIcon className="text-muted-foreground" />
            <span className="flex-1">{t('me.vault.trash')}</span>
          </RowLink>
        </>,
      )}
    </Section>
  )
}

function SharedWithMe() {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const shared = useAccounts().data?.items.filter((a) => a.owner.id !== user.id) ?? []
  return (
    <Section id="me-shared" title={t('me.shared.title')}>
      {shared.length === 0 ? (
        <p className="px-1 text-sm text-muted-foreground">{t('me.shared.empty')}</p>
      ) : (
        listCard(
          shared.map((account) => (
            <Row key={account.id}>
              <Avatar
                size="sm"
                name={account.owner.displayName}
                colorIndex={account.owner.avatarColor}
              />
              <span className="flex-1">{account.name}</span>
              <span className="text-cap text-muted-foreground">
                {account.access === 'viewer' ? t('me.shared.viewer') : t('me.shared.all')}
              </span>
            </Row>
          )),
        )
      )}
    </Section>
  )
}

function Security() {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const [dialog, setDialog] = useState<'password' | 'totp' | null>(null)
  return (
    <Section id="me-security" title={t('me.security.title')}>
      {listCard(
        <>
          <RowButton onClick={() => setDialog('password')}>
            <span className="flex-1">{t('me.security.password')}</span>
          </RowButton>
          <RowButton
            onClick={() => setDialog('totp')}
            trailing={
              <Pill tone={user.totp.enabled ? 'ok' : 'off'}>
                {user.totp.enabled ? t('common.enabled') : t('common.disabled')}
              </Pill>
            }
          >
            <span className="flex flex-1 flex-col">
              <span>{t('me.security.totp')}</span>
              <span className="text-cap text-muted-foreground">
                {user.totp.enabled
                  ? t('me.security.totpOn', { count: user.totp.recoveryCodesRemaining ?? 0 })
                  : t('me.security.totpOff')}
              </span>
            </span>
          </RowButton>
        </>,
      )}
      <ChangePasswordDialog
        open={dialog === 'password'}
        onOpenChange={(open) => setDialog(open ? 'password' : null)}
      />
      <TotpDialog
        open={dialog === 'totp'}
        onOpenChange={(open) => setDialog(open ? 'totp' : null)}
      />
    </Section>
  )
}

function Preferences() {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const theme = useThemePreference()
  const setTheme = useSetTheme()
  const [languageOpen, setLanguageOpen] = useState(false)
  const chosen = user.preferences.language
  const languageName = chosen
    ? resources[chosen].translation.meta.nativeName
    : t('me.preferences.followBrowserCurrent', {
        name: resources[languageFor(null)].translation.meta.nativeName,
      })
  return (
    <Section id="me-preferences" title={t('me.preferences.title')}>
      {listCard(
        <>
          <RowButton
            onClick={() => setLanguageOpen(true)}
            trailing={<span className="text-sm text-muted-foreground">{languageName}</span>}
          >
            <span className="flex-1">{t('me.preferences.language')}</span>
          </RowButton>
          <Row className="flex-wrap">
            <span id="me-theme-label" className="flex-1">
              {t('me.preferences.appearance')}
            </span>
            <SegmentedControl<ThemePreference>
              aria-labelledby="me-theme-label"
              size="touch"
              value={theme}
              onValueChange={setTheme}
              options={[
                { value: 'system', label: t('me.preferences.system') },
                { value: 'light', label: t('me.preferences.light') },
                { value: 'dark', label: t('me.preferences.dark') },
              ]}
            />
          </Row>
        </>,
      )}
      <LanguageDialog open={languageOpen} onOpenChange={setLanguageOpen} />
    </Section>
  )
}

function NotificationChannels() {
  const { t } = useTranslation()
  const channels = useChannels()
  const update = useUpdateChannel()
  const items = channels.data?.items ?? []
  return (
    <Section id="me-notifications" title={t('me.notifications.title')}>
      {channels.isPending ? (
        <Skeleton className="h-28 rounded-xl" />
      ) : items.length === 0 ? (
        <p className="px-1 text-sm text-muted-foreground">{t('me.notifications.none')}</p>
      ) : (
        listCard(
          items.map((channel) => {
            const labelId = `channel-${channel.id}`
            return (
              <Row key={channel.id}>
                <span id={labelId} className="flex flex-1 flex-col">
                  <span>{channel.name}</span>
                  <span className="text-cap text-muted-foreground">
                    {channel.kind === 'ntfy' ? t('me.notifications.ntfy') : (channel.address ?? '')}
                  </span>
                </span>
                <Switch
                  checked={channel.enabled}
                  aria-labelledby={labelId}
                  disabled={update.isPending}
                  onCheckedChange={(enabled) => update.mutate({ id: channel.id, enabled })}
                />
              </Row>
            )
          }),
        )
      )}
    </Section>
  )
}

/** Me: personal settings, the user's iCloud accounts and vault, and the way into administration on phones. */
export function Component() {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const desktop = useIsDesktop()
  const signOut = useSignOut()
  const admin = user.role === 'admin' || user.role === 'super_admin'
  return (
    <PageBody width="narrow" className="gap-6 md:gap-6">
      <PageHeader title={t('me.title')} />
      <div className="flex items-center gap-3.5">
        <Avatar size="lg" name={user.displayName} colorIndex={user.avatarColor} />
        <div className="flex-1">
          <p className="text-md">{user.displayName}</p>
          <p className="text-cap text-muted-foreground">
            {t('me.identity', { username: user.username, role: t(`role.${user.role}`) })}
          </p>
        </div>
      </div>
      {admin && !desktop ? <AdminEntry /> : null}
      <MyAccounts />
      <Vault />
      <SharedWithMe />
      <Security />
      <Preferences />
      <NotificationChannels />
      <Button
        variant="danger-ghost"
        block
        className="h-12"
        disabled={signOut.isPending}
        onClick={() => signOut.mutate()}
      >
        {t('me.signOut')}
      </Button>
    </PageBody>
  )
}
