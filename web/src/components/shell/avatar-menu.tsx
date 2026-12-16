import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'
import { Popover } from 'radix-ui'

import {
  useAccounts,
  useAttention,
  useCurrentUser,
  useNeedsActionCount,
  useSignOut,
  useVaultSummary,
} from '@/api/queries'
import type { ThemePreference } from '@/api/types'
import { paths } from '@/app/paths'
import { useSetLanguage, useSetTheme } from '@/app/preferences'
import { ChevronRightIcon, UndoIcon } from '@/components/icons/icons'
import {
  NavAboutIcon,
  NavAccountsIcon,
  NavBellIcon,
  NavSignOutIcon,
  NavSystemIcon,
  NavVaultIcon,
} from '@/components/icons/nav-icons'
import { Avatar } from '@/components/ui/avatar'
import { Count } from '@/components/ui/badge'
import { SegmentedControl } from '@/components/ui/segmented'
import { Sheet, SheetContent, SheetTitle, SheetTrigger } from '@/components/ui/sheet'
import { languages, nativeName } from '@/i18n'
import { roleLabel } from '@/i18n/labels'
import { formatBytes, formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { useThemePreference } from '@/lib/theme'
import { cn } from '@/lib/utils'
import { useActing, type Acting } from '@/features/acting/acting'
import { useGoBack } from '@/features/acting/go-back'
import { ActingIcon } from '@/features/acting/acting-icon'

/** The avatar button: round, 44 × 44, inside a glass capsule (or itself the glass on phones). */
function AvatarButton({
  className,
  glass = false,
  'aria-label': label,
  ...props
}: React.ComponentProps<'button'> & { glass?: boolean }) {
  const user = useCurrentUser()
  const acting = useActing()
  const { t } = useTranslation()
  return (
    <button
      type="button"
      aria-label={
        label ??
        (acting
          ? t('{name} (signed in as {person}): settings and account', {
              name: acting.admin.displayName,
              person: user.displayName,
            })
          : t('{name}: settings and account', { name: user.displayName }))
      }
      className={cn(
        'group/avatar inline-grid size-11 shrink-0 place-items-center rounded-full p-0',
        glass ? 'glass' : 'border-0 bg-transparent',
        className,
      )}
      {...props}
    >
      <span className="relative inline-grid">
        <Avatar
          name={user.displayName}
          colorIndex={user.avatarColor}
          className="group-aria-expanded/avatar:shadow-[0_0_0_2px_var(--glass-selected),0_0_0_4px_var(--primary)]"
        />
        {acting ? <SmallOwn acting={acting} className="-right-1 -bottom-1" /> : null}
      </span>
    </button>
  )
}

function useMenuFacts() {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const attention = useAttention().data
  const accounts = useAccounts().data?.items
  const vault = useVaultSummary().data
  const admin = user.role === 'admin' || user.role === 'super_admin'
  const needing =
    new Set(
      [...(attention?.accounts ?? []), ...(attention?.folders ?? [])].map((account) => account.id),
    ).size +
    (attention?.systemWarnings ?? 0) +
    (attention?.storage?.length ?? 0)
  const settingsLine =
    needing > 0
      ? t('{count} need attention', { count: needing, defaultValue_one: '{count} needs attention' })
      : admin
        ? t('Everything is backed up as it should be')
        : null
  const accountsLine =
    accounts === undefined
      ? null
      : accounts.length === 0
        ? t('None linked yet')
        : t('{count} accounts', { count: accounts.length, defaultValue_one: '{count} account' })
  const vaultLine =
    vault && vault.freedBytes > 0
      ? t('{size} freed in iCloud', { size: formatBytes(vault.freedBytes) })
      : vault && vault.onlyInVaultCount > 0
        ? t('{n} kept only here', { n: formatNumber(vault.onlyInVaultCount) })
        : null
  return {
    user,
    admin,
    needing,
    settingsLine,
    accountsLine,
    vaultLine,
    update: admin ? (attention?.update?.version ?? null) : null,
  }
}

/** Appearance and language, switched where they are (a segmented control each). */
function QuickSwitches() {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const theme = useThemePreference()
  const setTheme = useSetTheme()
  const setLanguage = useSetLanguage()
  const language = user.preferences.language ?? 'browser'
  const acting = useActing()
  return (
    <div className="flex flex-col gap-1 px-2.5 py-1">
      {acting ? (
        // Changed while signed in as someone, they are the person's.
        <p className="pt-1 text-cap text-muted-foreground">
          {t("{name}'s preferences", { name: acting.person.displayName })}
        </p>
      ) : null}
      <div className="flex min-h-12 items-center justify-between gap-3 text-sm">
        <span id="avatar-theme">{t('Appearance')}</span>
        <SegmentedControl<ThemePreference>
          aria-labelledby="avatar-theme"
          value={theme}
          onValueChange={setTheme}
          options={[
            { value: 'system', label: t('System') },
            { value: 'light', label: t('Light') },
            { value: 'dark', label: t('Dark') },
          ]}
        />
      </div>
      <div className="flex min-h-12 items-center justify-between gap-3 text-sm">
        <span id="avatar-language">{t('Language')}</span>
        <SegmentedControl<string>
          aria-labelledby="avatar-language"
          value={language}
          onValueChange={(value) => setLanguage(value === 'browser' ? null : value)}
          options={[
            { value: 'browser', label: t('Browser', { context: 'language' }) },
            ...languages.map((code) => ({ value: code, label: nativeName(code) })),
          ]}
        />
      </div>
    </div>
  )
}

/** The super administrator's own avatar, small, on the person's (while signed in as them). */
function SmallOwn({ acting, className }: { acting: Acting; className?: string }) {
  return (
    <Avatar
      name={acting.admin.displayName}
      colorIndex={acting.admin.avatarColor}
      className={cn('absolute size-4 text-[9.5px] shadow-[0_0_0_2px_var(--popover)]', className)}
    />
  )
}

function Header() {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const acting = useActing()
  return (
    <div className="flex items-center gap-3 px-2.5 pt-1.5 pb-2.5">
      <span className="relative inline-grid shrink-0">
        <Avatar size="lg" name={user.displayName} colorIndex={user.avatarColor} />
        {acting ? (
          <SmallOwn acting={acting} className="-right-1 -bottom-1 size-[22px] text-[11px]" />
        ) : null}
      </span>
      <div className="flex min-w-0 flex-col">
        <span className="truncate text-md">{user.displayName}</span>
        <span className="truncate text-cap text-muted-foreground">
          {t('{role} · {username}', { role: roleLabel(t, user.role), username: user.username })}
        </span>
      </div>
    </div>
  )
}

/** Who is at the keyboard, while the super administrator is signed in as someone. */
function ActingLine() {
  const { t } = useTranslation()
  const acting = useActing()
  if (!acting) return null
  return (
    <p className="mb-1.5 flex items-center gap-2.5 rounded-[14px] bg-foreground px-3 py-2.5 text-[13px] leading-[18px] text-background">
      <ActingIcon size={18} className="shrink-0" />
      <span className="flex-1">
        {t("You're {name}, using the site as {person}", {
          name: acting.admin.displayName,
          person: acting.person.displayName,
        })}
      </span>
    </p>
  )
}

function ItemBody({
  icon,
  title,
  line,
  tone,
  trailing,
}: {
  icon: ReactNode
  title: string
  line: string | null
  tone?: 'warn'
  trailing?: ReactNode
}) {
  return (
    <>
      <span className="inline-grid size-9 shrink-0 place-items-center rounded-[10px] bg-muted text-foreground">
        {icon}
      </span>
      <span className="flex min-w-0 flex-1 flex-col">
        <span className="font-semibold">{title}</span>
        {line ? (
          <span
            className={cn(
              'truncate text-cap text-muted-foreground',
              tone === 'warn' && 'text-st-warn',
            )}
          >
            {line}
          </span>
        ) : null}
      </span>
      {trailing ?? <ChevronRightIcon size={18} className="text-muted-foreground" />}
    </>
  )
}

/**
 * The avatar's menu: settings and administration (what needs attention is
 * said on that row), iCloud accounts, the vault, quick switches for the
 * appearance and the language, a new version (administrators) and signing
 * out. A popover of thick glass on desktops; a sheet from the bottom on
 * phones, with notifications too.
 */
export function AvatarMenu({ className, bare = false }: { className?: string; bare?: boolean }) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const navigate = useNavigate()
  const signOut = useSignOut()
  const facts = useMenuFacts()
  const bell = useNeedsActionCount()
  const [open, setOpen] = useState(false)
  const settingsName = facts.admin ? t('Settings and administration') : t('Settings')
  const acting = useActing()
  const back = useGoBack()
  const signOutBody = (
    <>
      <NavSignOutIcon />
      <span className="flex min-w-0 flex-1 flex-col">
        <span>{t('Sign out')}</span>
        {acting ? (
          // Signing out ends it too: the session is the super administrator's.
          <span className="text-cap text-muted-foreground">
            {t('Signs {name} out, which also ends signing in as {person}', {
              name: acting.admin.displayName,
              person: acting.person.displayName,
            })}
          </span>
        ) : null}
      </span>
    </>
  )

  const go = (to: string) => {
    setOpen(false)
    void navigate(to)
  }
  const row = (key: string, onClick: () => void, body: ReactNode) => (
    <button
      key={key}
      type="button"
      onClick={onClick}
      className="flex min-h-14 w-full items-center gap-3 rounded-[14px] border-0 bg-transparent px-2.5 py-2 text-left text-[15px] hover:bg-glass-hover focus-visible:outline-offset-[-2px] md:min-h-12 md:text-[14px]"
    >
      {body}
    </button>
  )

  if (desktop) {
    // A popover, not a menu: it holds rows and two switches of segments.
    return (
      <Popover.Root open={open} onOpenChange={setOpen}>
        <Popover.Trigger asChild>
          <AvatarButton className={className} />
        </Popover.Trigger>
        <Popover.Portal>
          <Popover.Content
            align="end"
            sideOffset={10}
            collisionPadding={16}
            aria-label={t('Settings and account')}
            className="glass-thick z-50 flex w-[340px] max-w-[calc(100vw-32px)] flex-col rounded-[22px] p-2 text-popover-foreground outline-none"
          >
            <Header />
            <ActingLine />
            {row(
              'settings',
              () => go(paths.settings),
              <ItemBody
                icon={<NavSystemIcon size={18} />}
                title={settingsName}
                line={facts.settingsLine}
                tone={facts.needing > 0 ? 'warn' : undefined}
              />,
            )}
            {row(
              'accounts',
              () => go(paths.accounts),
              <ItemBody
                icon={<NavAccountsIcon size={18} />}
                title={t('iCloud accounts')}
                line={facts.accountsLine}
              />,
            )}
            {row(
              'vault',
              () => go(paths.vault),
              <ItemBody
                icon={<NavVaultIcon size={18} />}
                title={t('Vault')}
                line={facts.vaultLine}
              />,
            )}
            <div className="mx-2.5 my-1.5 h-px bg-border" />
            <QuickSwitches />
            <div className="mx-2.5 my-1.5 h-px bg-border" />
            {facts.update
              ? row(
                  'update',
                  () => go(paths.about),
                  <>
                    <NavAboutIcon />
                    <span className="flex-1">
                      {t('New version {version}', { version: facts.update })}
                    </span>
                    <span aria-hidden="true" className="size-2 rounded-full bg-primary" />
                  </>,
                )
              : null}
            {acting
              ? row(
                  'return',
                  () => {
                    setOpen(false)
                    back.go()
                  },
                  <>
                    <UndoIcon />
                    <span className="flex-1 font-semibold">{t('Return to your account')}</span>
                  </>,
                )
              : null}
            {row('sign-out', () => signOut.mutate(), signOutBody)}
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>
    )
  }

  return (
    <Sheet open={open} onOpenChange={setOpen}>
      <SheetTrigger asChild>
        <AvatarButton
          glass={!bare}
          className={cn('relative', className)}
          aria-label={
            bell > 0
              ? t('{name}: settings and account, {count} notifications need attention', {
                  name: facts.user.displayName,
                  count: bell,
                  defaultValue_one:
                    '{name}: settings and account, {count} notification needs attention',
                })
              : undefined
          }
        />
      </SheetTrigger>
      <SheetContent
        aria-describedby={undefined}
        className="px-3 pb-[max(22px,env(safe-area-inset-bottom))]"
      >
        <SheetTitle className="sr-only">{t('Settings and account')}</SheetTitle>
        <Header />
        <ActingLine />
        <div className="flex flex-col gap-0.5">
          {row(
            'notifications',
            () => go(paths.notifications),
            <ItemBody
              icon={<NavBellIcon size={18} />}
              title={t('Notifications')}
              line={null}
              trailing={
                bell > 0 ? (
                  <Count>{formatNumber(bell)}</Count>
                ) : (
                  <ChevronRightIcon size={18} className="text-muted-foreground" />
                )
              }
            />,
          )}
          {row(
            'settings',
            () => go(paths.settings),
            <ItemBody
              icon={<NavSystemIcon size={18} />}
              title={settingsName}
              line={
                facts.update
                  ? t('New version {version}', { version: facts.update })
                  : facts.settingsLine
              }
              tone={facts.needing > 0 ? 'warn' : undefined}
            />,
          )}
          {row(
            'accounts',
            () => go(paths.accounts),
            <ItemBody
              icon={<NavAccountsIcon size={18} />}
              title={t('iCloud accounts')}
              line={facts.accountsLine}
            />,
          )}
          {row(
            'vault',
            () => go(paths.vault),
            <ItemBody
              icon={<NavVaultIcon size={18} />}
              title={t('Vault')}
              line={facts.vaultLine}
            />,
          )}
        </div>
        <div className="my-1.5 h-px bg-border" />
        <QuickSwitches />
        <div className="my-1.5 h-px bg-border" />
        {acting
          ? row(
              'return',
              () => {
                setOpen(false)
                back.go()
              },
              <>
                <UndoIcon />
                <span className="flex-1 font-semibold">{t('Return to your account')}</span>
              </>,
            )
          : null}
        {row('sign-out', () => signOut.mutate(), signOutBody)}
      </SheetContent>
    </Sheet>
  )
}
