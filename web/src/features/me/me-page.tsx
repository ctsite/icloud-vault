import type { TFunction } from 'i18next'
import { useState, type ReactNode } from 'react'
import { Trans, useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { ChangePasswordDialog } from './change-password-dialog'
import { ChannelRow } from './channel-row'
import { NotificationChoices } from './notification-choices'
import { TotpDialog } from './totp-dialog'

import { usePasskeys } from '@/api/passkeys'
import { useSessions } from '@/api/personal'
import {
  useAccounts,
  useChannels,
  useCurrentUser,
  useSuperAdministrator,
  useVaultSummary,
} from '@/api/queries'
import type { AccountSummary } from '@/api/types'
import { paths } from '@/app/paths'
import {
  EyeIcon,
  FreeSpaceIcon,
  HistoryIcon,
  InfoCircleIcon,
  PlusIcon,
  TrashIcon,
} from '@/components/icons/icons'
import { PersonAvatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { Progress } from '@/components/ui/progress'
import { Row, RowButton, RowLink } from '@/components/ui/row-link'
import { Skeleton } from '@/components/ui/states'
import { Pill, StatusPill } from '@/components/ui/status'
import { usePasskeyAvailability } from '@/features/passkeys/hooks'
import { PasskeysDialog } from '@/features/passkeys/passkeys-dialog'
import { accountStatusLine, joinNames } from '@/i18n/labels'
import { formatBytes, formatDay, formatNumber, formatWhen } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'
import { useActing } from '@/features/acting/acting'
import { ActingBlock, ActingRow } from '@/features/acting/unavailable'

/*
 * The sections of the personal settings, shared by the pages of the
 * settings space: the user's iCloud accounts and the ones shared with them,
 * the vault, sign-in and security, and notifications.
 */

export function Section({
  id,
  title,
  children,
  className,
  titleHidden = false,
}: {
  id: string
  title: string
  children: ReactNode
  className?: string
  /** On a page of its own the page's title already says it: the heading is for screen readers only. */
  titleHidden?: boolean
}) {
  if (titleHidden) {
    return (
      <section aria-label={title} className={cn('flex flex-col gap-2.5', className)}>
        {children}
      </section>
    )
  }
  return (
    <section aria-labelledby={id} className={cn('flex flex-col gap-2.5', className)}>
      <h2 id={id} className="px-1 text-sm font-semibold text-muted-foreground">
        {title}
      </h2>
      {children}
    </section>
  )
}

// eslint-disable-next-line react-refresh/only-export-components -- shared with the settings pages
export function listCard(children: ReactNode) {
  return <div className="overflow-hidden rounded-2xl border border-border bg-card">{children}</div>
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
            <Link to={paths.account(account.id)} className="hover:underline">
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
              {t(
                'The super administrator, {name}, can sign in as you and then sees it too; each time is written to the audit log.',
                { name: superAdmin.displayName },
              )}
            </span>
          </p>
        ) : null}
      </div>
      <Button asChild block={!desktop} className={cn('self-start', !desktop && 'h-11')}>
        <Link to={paths.account(account.id, 'access')}>{t('Manage viewers')}</Link>
      </Button>
    </div>
  )
}

export function MyAccounts() {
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

/** Whether any account the user owns backs its files up. */
function useSeesFilesBackedUp(): boolean {
  const user = useCurrentUser()
  return (
    useAccounts().data?.items.some((a) => a.owner?.id === user.id && a.files?.enabled === true) ??
    false
  )
}

export function Vault({ always = false }: { always?: boolean }) {
  const { t } = useTranslation()
  const acting = useActing()
  const vault = useVaultSummary().data
  const user = useCurrentUser()
  const owns = useAccounts().data?.items.some((a) => a.owner?.id === user.id) ?? false
  // Files kept only here, for those who back files up (or still keep some).
  const backsUpFiles = useSeesFilesBackedUp()
  const files = vault?.files
  const showFiles = !!files && (files.onlyInVaultCount > 0 || files.trashCount > 0 || backsUpFiles)
  // Without accounts of one's own and nothing kept, there is no vault to show (except on its own page).
  if (!always && !owns && !(vault && (vault.trashCount > 0 || vault.onlyInVaultCount > 0))) {
    return null
  }
  return (
    <Section id="me-vault" title={t('Vault')} titleHidden={always}>
      {listCard(
        <>
          <div
            className={cn(
              'grid gap-3 p-4',
              showFiles ? 'grid-cols-2 md:grid-cols-3' : 'grid-cols-2',
            )}
          >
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
            {showFiles ? (
              <div>
                <p className="text-[24px] leading-[30px] font-semibold tabular-nums">
                  {t('{n} files', {
                    defaultValue_one: '{n} file',
                    count: files.onlyInVaultCount,
                    n: formatNumber(files.onlyInVaultCount),
                  })}
                </p>
                <p className="text-cap text-muted-foreground">{t('Files only in the vault')}</p>
              </div>
            ) : null}
          </div>
          {acting ? (
            // Freeing iCloud storage is the person's own (`403 auth.impersonating`).
            <ActingRow
              className="border-t border-border"
              title={t("While signed in as {name}, iCloud storage can't be freed", {
                name: acting.person.displayName,
              })}
            >
              {t(
                'It moves photos in iCloud to Recently Deleted, the one thing that changes iCloud, so {name} does it after signing in themself.',
                { name: acting.person.displayName },
              )}
            </ActingRow>
          ) : (
            <RowLink to="/free-space" className="border-t border-border">
              <FreeSpaceIcon className="text-primary" />
              <span className="flex-1">{t('Free up iCloud storage')}</span>
            </RowLink>
          )}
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
          {showFiles ? (
            <>
              <RowLink to={paths.filesLeft}>
                <HistoryIcon className="text-muted-foreground" />
                <span className="flex-1">{t('Files recently deleted in iCloud')}</span>
              </RowLink>
              <RowLink
                to={paths.filesTrash}
                trailing={
                  files.trashCount > 0 ? (
                    <span className="text-cap text-muted-foreground tabular-nums">
                      {t('{n} items', {
                        defaultValue_one: '{n} item',
                        count: files.trashCount,
                        n: formatNumber(files.trashCount),
                      })}
                    </span>
                  ) : undefined
                }
              >
                <TrashIcon className="text-muted-foreground" />
                <span className="flex-1">{t('Files in the trash')}</span>
              </RowLink>
            </>
          ) : null}
        </>,
      )}
    </Section>
  )
}

export function SharedWithMe() {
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
    <RowLink to={`${paths.security}/sessions`}>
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

export function Security({ titleHidden = false }: { titleHidden?: boolean }) {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const acting = useActing()
  const superAdmin = useSuperAdministrator()
  const [dialog, setDialog] = useState<'password' | 'totp' | 'passkeys' | null>(null)
  if (acting) {
    // The person's own sign-in: not to be seen or changed by anyone else.
    const name = acting.person.displayName
    return (
      <Section id="me-security" title={t('Sign-in and security')} titleHidden={titleHidden}>
        <ActingBlock
          headingLevel={titleHidden ? 'h2' : 'h3'}
          title={t("While signed in as {name}, this can't be seen or changed", { name })}
        >
          <p>
            {t(
              'It is their password, passkeys, two-step verification and recovery codes, and the browsers they are signed in on. Only they see it, signed in themself.',
            )}
          </p>
          <p>
            {t(
              'To reset their password, turn off two-step verification or sign them out of every browser: return to your account and choose {name} in Users and access.',
              { name },
            )}
          </p>
        </ActingBlock>
      </Section>
    )
  }
  return (
    <Section id="me-security" title={t('Sign-in and security')} titleHidden={titleHidden}>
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
      {superAdmin && superAdmin.id !== user.id ? (
        <p className="flex items-start gap-2 text-cap text-muted-foreground">
          <InfoCircleIcon size={16} className="mt-0.5 shrink-0" />
          <span>
            {t(
              "The super administrator, {name}, can sign in as you, for example to help with a setting; each time is written to the audit log. Meanwhile this page can't be seen or changed.",
              { name: superAdmin.displayName },
            )}
          </span>
        </p>
      ) : null}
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

export function NotificationChannels({ titleHidden = false }: { titleHidden?: boolean }) {
  const { t } = useTranslation()
  const channels = useChannels()
  const items = channels.data?.items ?? []
  return (
    <Section id="me-notifications" title={t('Notifications')} titleHidden={titleHidden}>
      <NotificationChoices />
      {/* Outside channels only when an administrator has set some up. */}
      {channels.isPending || items.length > 0 ? (
        titleHidden ? (
          <h2 className="mt-2 px-1 text-sm font-semibold text-muted-foreground">{t('Channels')}</h2>
        ) : (
          <h3 className="mt-2 px-1 text-sm font-semibold text-muted-foreground">{t('Channels')}</h3>
        )
      ) : null}
      {channels.isPending ? (
        <Skeleton className="h-28 rounded-xl" />
      ) : items.length === 0 ? null : (
        <div className="flex flex-col overflow-hidden rounded-2xl border border-border bg-card [&>*+*]:border-t [&>*+*]:border-border">
          {items.map((channel) => (
            <ChannelRow key={channel.id} channel={channel} />
          ))}
        </div>
      )}
    </Section>
  )
}
