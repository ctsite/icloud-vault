import { useTranslation } from 'react-i18next'
import { Link, NavLink, useNavigate } from 'react-router'

import { adminNav, mainNav, type NavEntry } from './nav-config'

import { useAttention, useCurrentUser, useSignOut } from '@/api/queries'
import type { ThemePreference } from '@/api/types'
import { useSetLanguage, useSetTheme } from '@/app/preferences'
import { NavSignOutIcon } from '@/components/icons/nav-icons'
import { ProductMark } from '@/components/icons/product-mark'
import { Avatar } from '@/components/ui/avatar'
import { Count } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Dot } from '@/components/ui/status'
import { Tooltip } from '@/components/ui/tooltip'
import { languages, resources } from '@/i18n'
import { formatNumber } from '@/lib/format'
import { useThemePreference } from '@/lib/theme'
import { cn } from '@/lib/utils'

export const navItemClass = cn(
  'nav-item flex h-10 items-center gap-3 rounded-lg px-3 text-[14.5px] font-medium whitespace-nowrap text-muted-foreground',
  'hover:bg-muted hover:text-foreground',
  'aria-[current=page]:bg-primary-soft aria-[current=page]:font-semibold aria-[current=page]:text-primary-soft-foreground',
)

export const navLabelClass = 'mt-4 mb-1 px-3 text-[12.5px] font-semibold text-faint-foreground'

function SidebarLink({
  entry,
  trailing,
  srExtra,
}: {
  entry: NavEntry
  trailing?: React.ReactNode
  srExtra?: string
}) {
  const { t } = useTranslation()
  const Icon = entry.icon
  return (
    <NavLink to={entry.to} end={entry.end} className={navItemClass}>
      <Icon />
      {t(`nav.${entry.key}`)}
      {srExtra ? <span className="sr-only">{`, ${srExtra}`}</span> : null}
      {trailing}
    </NavLink>
  )
}

function UserMenu() {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const navigate = useNavigate()
  const theme = useThemePreference()
  const setTheme = useSetTheme()
  const setLanguage = useSetLanguage()
  const signOut = useSignOut()
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          className="flex min-w-0 flex-1 items-center gap-2.5 rounded-lg border-0 bg-transparent py-1 pr-1 pl-2 text-left hover:bg-muted"
        >
          <Avatar name={user.displayName} colorIndex={user.avatarColor} />
          <span className="flex min-w-0 flex-1 flex-col">
            <span className="truncate text-sm font-semibold">{user.displayName}</span>
            <span className="text-cap text-muted-foreground">{t(`role.${user.role}`)}</span>
          </span>
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent side="top" align="start" className="w-[232px]">
        <DropdownMenuItem onSelect={() => void navigate('/me')}>{t('nav.me')}</DropdownMenuItem>
        <DropdownMenuSeparator />
        <DropdownMenuLabel>{t('shell.appearance')}</DropdownMenuLabel>
        <DropdownMenuRadioGroup
          value={theme}
          onValueChange={(value) => setTheme(value as ThemePreference)}
        >
          <DropdownMenuRadioItem value="system">{t('me.preferences.system')}</DropdownMenuRadioItem>
          <DropdownMenuRadioItem value="light">{t('me.preferences.light')}</DropdownMenuRadioItem>
          <DropdownMenuRadioItem value="dark">{t('me.preferences.dark')}</DropdownMenuRadioItem>
        </DropdownMenuRadioGroup>
        <DropdownMenuSeparator />
        <DropdownMenuLabel>{t('shell.language')}</DropdownMenuLabel>
        <DropdownMenuRadioGroup
          value={user.preferences.language ?? 'browser'}
          onValueChange={(value) =>
            setLanguage(value === 'browser' ? null : (value as (typeof languages)[number]))
          }
        >
          <DropdownMenuRadioItem value="browser">
            {t('me.preferences.followBrowser')}
          </DropdownMenuRadioItem>
          {languages.map((language) => (
            <DropdownMenuRadioItem key={language} value={language} lang={language}>
              {resources[language].translation.meta.nativeName}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
        <DropdownMenuSeparator />
        <DropdownMenuItem onSelect={() => signOut.mutate()}>{t('nav.signOut')}</DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** The desktop navigation: main items, the administration group by role, the user. */
export function Sidebar({ className }: { className?: string }) {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const attention = useAttention().data
  const signOut = useSignOut()
  const admin = user.role === 'admin' || user.role === 'super_admin'
  const accountsNeedingAction = attention?.accounts.length ?? 0
  const updateVersion = attention?.update?.version
  const systemWarnings = attention?.systemWarnings ?? 0

  return (
    // The column runs the full height of the page; its contents stay in view while the page scrolls.
    <aside className={cn('w-[232px] shrink-0 border-r border-border bg-card', className)}>
      <div className="sticky top-0 flex h-dvh flex-col gap-1 overflow-y-auto px-4 py-5">
        <Link
          to="/"
          className="flex items-center gap-2.5 px-2 pt-1 pb-[18px] text-[16px] font-semibold tracking-[-0.005em] whitespace-nowrap"
        >
          <ProductMark size={28} />
          <span>{t('app.name')}</span>
        </Link>
        <nav aria-label={t('nav.main')} className="flex flex-col gap-0.5">
          {mainNav.map((entry) => (
            <SidebarLink key={entry.key} entry={entry} />
          ))}
        </nav>
        {admin ? (
          <>
            <p className={navLabelClass} id="nav-admin-label">
              {t('nav.admin')}
            </p>
            <nav aria-labelledby="nav-admin-label" className="flex flex-col gap-0.5">
              {adminNav.map((entry) => {
                if (entry.key === 'accounts' && accountsNeedingAction > 0) {
                  return (
                    <SidebarLink
                      key={entry.key}
                      entry={entry}
                      srExtra={t('nav.accountsNeedAction', { count: accountsNeedingAction })}
                      trailing={
                        <Count aria-hidden="true" className="ml-auto">
                          {formatNumber(accountsNeedingAction)}
                        </Count>
                      }
                    />
                  )
                }
                if (entry.key === 'system' && systemWarnings > 0) {
                  return (
                    <SidebarLink
                      key={entry.key}
                      entry={entry}
                      srExtra={t('nav.systemNeedsAttention')}
                      trailing={<Dot tone="warn" className="ml-auto" aria-hidden="true" />}
                    />
                  )
                }
                if (entry.key === 'about' && updateVersion) {
                  return (
                    <SidebarLink
                      key={entry.key}
                      entry={entry}
                      srExtra={t('nav.updateAvailable')}
                      trailing={<Dot className="ml-auto bg-primary" aria-hidden="true" />}
                    />
                  )
                }
                return <SidebarLink key={entry.key} entry={entry} />
              })}
            </nav>
          </>
        ) : null}
        <div className="mt-auto flex flex-col gap-3 pt-6">
          {accountsNeedingAction > 0 && attention ? (
            <Link
              to={admin ? '/admin' : '/me'}
              className="flex items-start gap-2.5 rounded-xl border border-border bg-card p-3 hover:bg-muted"
            >
              <Dot tone="warn" className="mt-[7px]" aria-hidden="true" />
              <span className="flex min-w-0 flex-col gap-0.5">
                <span className="text-sm font-semibold">
                  {t('shell.attentionTitle', { count: accountsNeedingAction })}
                </span>
                <span className="text-cap text-muted-foreground">
                  {attention.accounts
                    .map((account) =>
                      account.status === 'needs_reauth'
                        ? t('shell.attentionNeedsReauth', { account: account.name })
                        : t('shell.attentionError', { account: account.name }),
                    )
                    .join(t('common.clauseSeparator'))}
                </span>
              </span>
            </Link>
          ) : null}
          <div className="flex items-center gap-1 pt-1 pr-1">
            <UserMenu />
            <Tooltip content={t('nav.signOut')}>
              <Button
                variant="ghost"
                size="icon"
                className="ni-host"
                aria-label={t('nav.signOut')}
                onClick={() => signOut.mutate()}
              >
                <NavSignOutIcon />
              </Button>
            </Tooltip>
          </div>
        </div>
      </div>
    </aside>
  )
}
