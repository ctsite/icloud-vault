import type { TFunction } from 'i18next'
import { useState, type ReactNode } from 'react'
import { Trans, useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { ChangePasswordDialog } from './change-password-dialog'
import { LanguageDialog } from './language-dialog'
import { NotificationChoices } from './notification-choices'
import { TotpDialog } from './totp-dialog'

import { usePasskeys } from '@/api/passkeys'
import { useSessions } from '@/api/personal'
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
import { useSetTheme } from '@/app/preferences'
import {
  ChevronRightIcon,
  EyeIcon,
  FreeSpaceIcon,
  GaugeIcon,
  HistoryIcon,
  PlusIcon,
  TrashIcon,
} from '@/components/icons/icons'
import { PageBody, PageHeader } from '@/components/shell/page'
import { Avatar, PersonAvatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { Progress } from '@/components/ui/progress'
import { Row, RowButton, RowLink } from '@/components/ui/row-link'
import { SegmentedControl } from '@/components/ui/segmented'
import { Skeleton } from '@/components/ui/states'
import { Dot, Pill, StatusPill } from '@/components/ui/status'
import { Switch } from '@/components/ui/switch'
import { usePasskeyAvailability } from '@/features/passkeys/hooks'
import { PasskeysDialog } from '@/features/passkeys/passkeys-dialog'
import { languageFor, nativeName } from '@/i18n'
import { accountStatusLine, joinNames, roleLabel } from '@/i18n/labels'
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
  const summary =
    needing > 0 && update
      ? t('{count} iCloud accounts need attention; version {version} is available', {
          defaultValue_one:
            '{count} iCloud account needs attention; version {version} is available',
          count: needing,
          version: update,
        })
      : needing > 0
        ? t('{count} iCloud accounts need attention', {
            defaultValue_one: '{count} iCloud account needs attention',
            count: needing,
          })
        : update
          ? t('Version {version} is available', { version: update })
          : t('Accounts, users and system settings')
  return (
    <Link
      to="/admin"
      className="flex min-h-[60px] items-center gap-3.5 rounded-xl border border-border bg-card px-3.5 py-2.5 hover:bg-muted"
    >
      <span className="grid size-9 place-items-center rounded-[10px] bg-primary-soft text-primary-soft-foreground">
        <GaugeIcon />
      </span>
      <span className="flex flex-1 flex-col">
        <span className="font-semibold">{t('Administration')}</span>
        <span className="text-cap text-muted-foreground">{summary}</span>
      </span>
      {update ? (
        <>
          <Dot className="bg-primary" aria-hidden="true" />
          <span className="sr-only">{t('New version available')}</span>
        </>
      ) : null}
      <ChevronRightIcon className="text-faint-foreground" />
    </Link>
  )
}

function accountLine(t: TFunction, account: AccountSummary): string {
  return accountStatusLine(t, account.status, {
    items: formatNumber(account.itemCount),
    date: account.statusSince ? formatDay(account.statusSince) : '',
    when: account.lastSuccessAt ? formatWhen(account.lastSuccessAt) : '',
  })
}

function MyAccountCard({ account }: { account: AccountSummary }) {
  const { t, i18n } = useTranslation()
  const user = useCurrentUser()
  const superAdmin = useSuperAdministrator()
  const desktop = useIsDesktop()
  const viewers = account.viewers.map((viewer) => viewer.displayName)
  return (
    <div className="flex flex-col gap-3.5 rounded-xl border border-border bg-card p-4">
      <div className="flex items-center gap-3">
        <PersonAvatar person={account.owner} />
        <div className="min-w-0 flex-1">
          <p className="font-semibold">
            <Link to={`/me/accounts/${encodeURIComponent(account.id)}`} className="hover:underline">
              {account.name}
            </Link>
          </p>
          <p className="truncate text-cap text-muted-foreground">{account.appleId}</p>
        </div>
      </div>
      <div className="flex flex-col gap-1">
        <span>
          <StatusPill status={account.status} />
        </span>
        <p className="text-sm text-muted-foreground tabular-nums">{accountLine(t, account)}</p>
        {account.sync?.total ? (
          <div className="mt-1.5 flex flex-col gap-1.5">
            <Progress
              value={Math.round((account.sync.done / account.sync.total) * 100)}
              tone="sync"
              label={t('Downloading {done} / {total}', {
                done: formatNumber(account.sync.done),
                total: formatNumber(account.sync.total),
              })}
            />
            <p aria-hidden="true" className="text-cap text-muted-foreground tabular-nums">
              {t('Downloading {done} / {total}', {
                done: formatNumber(account.sync.done),
                total: formatNumber(account.sync.total),
              })}
            </p>
          </div>
        ) : null}
      </div>
      {account.status === 'needs_reauth' ? (
        <Button
          variant="primary"
          size={desktop ? 'default' : 'lg'}
          block={!desktop}
          asChild
          className="self-start"
        >
          <Link to={`/accounts/${encodeURIComponent(account.id)}/verify`}>
            {t('Sign in again')}
          </Link>
        </Button>
      ) : null}
      <hr className="m-0 h-px border-0 bg-border" />
      <div className="flex flex-col gap-2">
        <p className="text-sm">
          <Trans
            i18nKey="<muted>Viewers:</muted> {names}"
            values={{ names: viewers.length > 0 ? joinNames(i18n.language, viewers) : t('None') }}
            components={{ muted: <span className="text-muted-foreground" /> }}
          />
        </p>
        {superAdmin && superAdmin.id !== user.id ? (
          <p className="flex items-start gap-2 text-sm">
            <EyeIcon size={18} className="mt-0.5 text-muted-foreground" />
            <span>
              {t("The super administrator, {name}, can see this account's photos.", {
                name: superAdmin.displayName,
              })}
            </span>
          </p>
        ) : null}
      </div>
      <Button asChild block={!desktop} className={cn('self-start', !desktop && 'h-11')}>
        <Link to={`/me/accounts/${encodeURIComponent(account.id)}#viewers`}>
          {t('Manage viewers')}
        </Link>
      </Button>
    </div>
  )
}

function MyAccounts() {
  const { t } = useTranslation()
  const accounts = useAccounts()
  const user = useCurrentUser()
  const mine = accounts.data?.items.filter((a) => a.owner?.id === user.id) ?? []
  return (
    <Section id="me-accounts" title={t('My iCloud accounts')}>
      {accounts.isPending ? (
        <Skeleton className="h-40 rounded-xl" />
      ) : mine.length === 0 ? (
        // Nothing to list: one line, then the way to link one.
        <p className="px-1 text-sm text-muted-foreground">
          {t('No iCloud account linked yet. Once linked, photos start syncing to this host.')}
        </p>
      ) : (
        mine.map((account) => <MyAccountCard key={account.id} account={account} />)
      )}
      <Button variant="ghost" block asChild className="h-12 text-primary">
        <Link to="/link">
          <PlusIcon />
          {mine.length === 0 ? t('Link an iCloud account') : t('Link another iCloud account')}
        </Link>
      </Button>
    </Section>
  )
}

function Vault() {
  const { t } = useTranslation()
  const vault = useVaultSummary().data
  const user = useCurrentUser()
  const owns = useAccounts().data?.items.some((a) => a.owner?.id === user.id) ?? false
  // Without accounts of one's own and nothing kept, there is no vault to show.
  if (!owns && !(vault && (vault.trashCount > 0 || vault.onlyInVaultCount > 0))) return null
  return (
    <Section id="me-vault" title={t('Vault')}>
      {listCard(
        <>
          <div className="grid grid-cols-2 gap-3 p-4">
            <div>
              <p className="text-[24px] leading-[30px] font-semibold text-primary tabular-nums">
                {vault ? formatBytes(vault.freedBytes) : '—'}
              </p>
              <p className="text-cap text-muted-foreground">{t('Freed in iCloud')}</p>
            </div>
            <div>
              <p className="text-[24px] leading-[30px] font-semibold tabular-nums">
                {vault
                  ? t('{n} photos', {
                      defaultValue_one: '{n} photo',
                      count: vault.onlyInVaultCount,
                      n: formatNumber(vault.onlyInVaultCount),
                    })
                  : '—'}
              </p>
              <p className="text-cap text-muted-foreground">{t('Kept only here')}</p>
            </div>
          </div>
          <RowLink to="/free-space" className="border-t border-border">
            <FreeSpaceIcon className="text-primary" />
            <span className="flex-1">{t('Free up iCloud storage')}</span>
          </RowLink>
          <RowLink to="/left-icloud">
            <HistoryIcon className="text-muted-foreground" />
            <span className="flex-1">{t('Recently deleted in iCloud')}</span>
          </RowLink>
          <RowLink
            to="/trash"
            trailing={
              vault && vault.trashCount > 0 ? (
                <span className="text-cap text-muted-foreground tabular-nums">
                  {t('{n} items', {
                    defaultValue_one: '{n} item',
                    count: vault.trashCount,
                    n: formatNumber(vault.trashCount),
                  })}
                </span>
              ) : undefined
            }
          >
            <TrashIcon className="text-muted-foreground" />
            <span className="flex-1">{t('Trash')}</span>
          </RowLink>
        </>,
      )}
    </Section>
  )
}

function SharedWithMe() {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const shared = useAccounts().data?.items.filter((a) => a.owner?.id !== user.id) ?? []
  // Nothing shared: no section.
  if (shared.length === 0) return null
  return (
    <Section id="me-shared" title={t('Shared with me')}>
      {listCard(
        shared.map((account) => (
          <Row key={account.id}>
            <PersonAvatar size="sm" person={account.owner} />
            <span className="flex-1">{account.name}</span>
            <span className="text-cap text-muted-foreground">
              {account.access === 'viewer' ? t('Viewer') : t('Super administrator')}
            </span>
          </Row>
        )),
      )}
    </Section>
  )
}

/** The way to the signed-in browsers, with how many there are. */
function SignedInBrowsersRow() {
  const { t } = useTranslation()
  const browsers = useSessions().data?.items.length
  return (
    <RowLink to="/me/sessions">
      <span className="flex flex-1 flex-col">
        <span>{t('Signed-in browsers')}</span>
        {browsers === undefined ? null : (
          <span className="text-cap text-muted-foreground tabular-nums">
            {t('Signed in on {count} browsers', {
              defaultValue_one: 'Signed in on {count} browser',
              count: browsers,
            })}
          </span>
        )}
      </span>
    </RowLink>
  )
}

/** Passkeys: how many, or what they are; still listed where this address can't use them. */
function PasskeysRow({ onOpen }: { onOpen: () => void }) {
  const { t } = useTranslation()
  const count = usePasskeys().data?.items.length
  const available = usePasskeyAvailability() === 'available'
  let detail: string | null = null
  if (count !== undefined && count > 0) {
    detail = t('{count} passkeys', { count, defaultValue_one: '{count} passkey' })
  } else if (count === 0) {
    detail = available
      ? t('Sign in with your fingerprint, face or screen lock')
      : t('Not available at this address')
  }
  return (
    <RowButton onClick={onOpen}>
      <span className="flex flex-1 flex-col">
        <span>{t('Passkeys')}</span>
        {detail ? (
          <span className="text-cap text-muted-foreground tabular-nums">{detail}</span>
        ) : null}
      </span>
    </RowButton>
  )
}

function Security() {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const [dialog, setDialog] = useState<'password' | 'totp' | 'passkeys' | null>(null)
  return (
    <Section id="me-security" title={t('Sign-in and security')}>
      {listCard(
        <>
          <RowButton onClick={() => setDialog('password')}>
            <span className="flex-1">{t('Change password')}</span>
          </RowButton>
          <RowButton
            onClick={() => setDialog('totp')}
            trailing={
              <Pill tone={user.totp.enabled ? 'ok' : 'off'}>
                {user.totp.enabled ? t('On') : t('Off')}
              </Pill>
            }
          >
            <span className="flex flex-1 flex-col">
              <span>{t('Two-step verification (TOTP)')}</span>
              <span className="text-cap text-muted-foreground">
                {user.totp.enabled
                  ? t('Authenticator app, {count} recovery codes left', {
                      defaultValue_one: 'Authenticator app, {count} recovery code left',
                      count: user.totp.recoveryCodesRemaining ?? 0,
                    })
                  : t('Recommended: also ask for a code from an authenticator app')}
              </span>
            </span>
          </RowButton>
          <PasskeysRow onOpen={() => setDialog('passkeys')} />
          <SignedInBrowsersRow />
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
      <PasskeysDialog
        open={dialog === 'passkeys'}
        onOpenChange={(open) => setDialog(open ? 'passkeys' : null)}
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
    ? nativeName(chosen)
    : t('Follow the browser ({name})', {
        name: nativeName(languageFor(null)),
      })
  return (
    <Section id="me-preferences" title={t('Language and appearance')}>
      {listCard(
        <>
          <RowButton
            onClick={() => setLanguageOpen(true)}
            trailing={<span className="text-sm text-muted-foreground">{languageName}</span>}
          >
            <span className="flex-1">{t('Language')}</span>
          </RowButton>
          <Row className="flex-wrap">
            <span id="me-theme-label" className="flex-1">
              {t('Appearance')}
            </span>
            <SegmentedControl<ThemePreference>
              aria-labelledby="me-theme-label"
              size="touch"
              value={theme}
              onValueChange={setTheme}
              options={[
                { value: 'system', label: t('System') },
                { value: 'light', label: t('Light') },
                { value: 'dark', label: t('Dark') },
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
    <Section id="me-notifications" title={t('Notifications')}>
      <NotificationChoices />
      {/* Outside channels only when an administrator has set some up. */}
      {channels.isPending || items.length > 0 ? (
        <h3 className="mt-2 px-1 text-sm font-semibold text-muted-foreground">{t('Channels')}</h3>
      ) : null}
      {channels.isPending ? (
        <Skeleton className="h-28 rounded-xl" />
      ) : items.length === 0 ? null : (
        listCard(
          items.map((channel) => {
            const labelId = `channel-${channel.id}`
            return (
              <Row key={channel.id}>
                <span id={labelId} className="flex flex-1 flex-col">
                  <span>{channel.name}</span>
                  <span className="text-cap text-muted-foreground">
                    {channel.kind === 'ntfy'
                      ? t('Things that need attention, on your phone')
                      : (channel.address ?? '')}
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
      <PageHeader title={t('Me')} />
      <div className="flex items-center gap-3.5">
        <Avatar size="lg" name={user.displayName} colorIndex={user.avatarColor} />
        <div className="flex-1">
          <p className="text-md">{user.displayName}</p>
          <p className="text-cap text-muted-foreground">
            {t('{username}, {role}', { username: user.username, role: roleLabel(t, user.role) })}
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
        {t('Sign out')}
      </Button>
    </PageBody>
  )
}
