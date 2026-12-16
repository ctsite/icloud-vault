import { createContext, useContext, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, Outlet, useLocation } from 'react-router'

import { AvatarMenu } from './avatar-menu'
import { ConnectionBanner } from './connection-banner'
import { GlassCapsule } from './library-shell'
import { isNavCurrent, settingsNav, type NavEntry, type NavGroup } from './nav-config'
import { NotificationBell } from './notification-center'
import { SkipLink } from './skip-link'

import { useAttention, useCurrentUser } from '@/api/queries'
import { paths } from '@/app/paths'
import { ArrowLeftIcon, ChevronLeftIcon, ChevronRightIcon } from '@/components/icons/icons'
import { ProductMark } from '@/components/icons/product-mark'
import { Count } from '@/components/ui/badge'
import { Dot } from '@/components/ui/status'
import { adminDescription, navLabel } from '@/i18n/labels'
import { formatNumber } from '@/lib/format'
import { useIsDesktop, useMediaQuery } from '@/lib/hooks'
import { cn } from '@/lib/utils'

/** Whether a page is shown inside the settings space (its pages leave the way back to it). */
export const InSettings = createContext(false)

export function useInSettings(): boolean {
  return useContext(InSettings)
}

export function useSettingsName(): string {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const admin = user.role === 'admin' || user.role === 'super_admin'
  return admin ? t('Settings and administration') : t('Settings')
}

/** What an entry of the list carries: a count of what needs attention, or a dot. */
function useMarks(): Partial<Record<NavEntry['key'], { node: ReactNode; sr: string }>> {
  const { t } = useTranslation()
  const attention = useAttention().data
  // An account counts once, whether its sync or its folders need someone.
  const accounts = new Set(
    [...(attention?.accounts ?? []), ...(attention?.folders ?? [])].map((account) => account.id),
  ).size
  const warnings = attention?.systemWarnings ?? 0
  // Disks expected to be full within 7 days (administrators).
  const disks = attention?.storage?.length ?? 0
  const update = attention?.update?.version
  const marks: Partial<Record<NavEntry['key'], { node: ReactNode; sr: string }>> = {}
  const needing = accounts + warnings + disks
  const attentionText = (count: number) =>
    t('{count} need attention', { defaultValue_one: '{count} needs attention', count })
  if (needing > 0) {
    marks.overview = {
      node: <Count aria-hidden="true">{formatNumber(needing)}</Count>,
      sr: attentionText(needing),
    }
  }
  if (accounts > 0) {
    marks.accounts = {
      node: <Count aria-hidden="true">{formatNumber(accounts)}</Count>,
      sr: attentionText(accounts),
    }
  }
  if (warnings > 0) {
    marks.system = { node: <Dot tone="warn" aria-hidden="true" />, sr: t('Needs attention') }
  }
  if (update) {
    marks.about = {
      node: <Dot className="bg-primary" aria-hidden="true" />,
      sr: t('New version available'),
    }
  }
  return marks
}

function groupLabel(t: ReturnType<typeof useTranslation>['t'], label: NavGroup['label']) {
  if (label === 'mine') return t('Mine', { context: 'settings' })
  if (label === 'administration') return t('Administration')
  return null
}

const itemClass = cn(
  'ni-host flex h-10 items-center gap-3 rounded-xl px-3 text-[14.5px] font-medium whitespace-nowrap text-foreground',
  'hover:bg-muted [&>svg]:text-muted-foreground',
  'aria-[current=page]:bg-primary-soft aria-[current=page]:font-semibold aria-[current=page]:text-primary-soft-foreground aria-[current=page]:[&>svg]:text-current',
)

/**
 * The list on the left (desktops): the only side list of the site. Where
 * the content would be narrower than 560 px beside it, it moves above the
 * content as rows of links (`row`).
 */
function SettingsList({ row = false }: { row?: boolean }) {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  const user = useCurrentUser()
  const admin = user.role === 'admin' || user.role === 'super_admin'
  const marks = useMarks()
  const name = useSettingsName()
  if (row) {
    return (
      <nav aria-label={name} className="px-5 pt-1 pb-3">
        <ul className="m-0 flex list-none flex-wrap gap-1 p-0">
          {settingsNav(admin)
            .flatMap((group) => group.entries)
            .map((entry) => {
              const Icon = entry.icon
              const mark = marks[entry.key]
              return (
                <li key={entry.key}>
                  <Link
                    to={entry.to}
                    aria-current={isNavCurrent(entry, pathname) ? 'page' : undefined}
                    className={cn(itemClass, 'h-11 rounded-full border border-border')}
                  >
                    <Icon />
                    <span>{navLabel(t, entry.key)}</span>
                    {mark ? (
                      <>
                        <span className="sr-only">{`, ${mark.sr}`}</span>
                        {mark.node}
                      </>
                    ) : null}
                  </Link>
                </li>
              )
            })}
        </ul>
      </nav>
    )
  }
  return (
    <nav
      aria-label={name}
      className="sticky top-[calc(76px+var(--acting-bar))] flex w-[252px] shrink-0 flex-col gap-0.5 self-start pt-1 pr-3 pb-6 pl-5"
    >
      {settingsNav(admin).map((group) => (
        <div key={group.label ?? 'first'} className="flex flex-col gap-0.5">
          {group.label ? (
            <p className="mt-[18px] mb-1 px-3 text-[12.5px] font-semibold text-muted-foreground">
              {groupLabel(t, group.label)}
            </p>
          ) : null}
          {group.entries.map((entry) => {
            const Icon = entry.icon
            const mark = marks[entry.key]
            return (
              <Link
                key={entry.key}
                to={entry.to}
                aria-current={isNavCurrent(entry, pathname) ? 'page' : undefined}
                className={itemClass}
              >
                <Icon />
                <span className="flex-1">{navLabel(t, entry.key)}</span>
                {mark ? (
                  <>
                    <span className="sr-only">{`, ${mark.sr}`}</span>
                    {mark.node}
                  </>
                ) : null}
              </Link>
            )
          })}
        </div>
      ))}
    </nav>
  )
}

/**
 * The phone's settings list (`/settings` on a phone): every page of the
 * space as a row, with what each is for; administration in its own group.
 */
export function SettingsPhoneList() {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const admin = user.role === 'admin' || user.role === 'super_admin'
  const marks = useMarks()
  return (
    <div className="flex flex-col gap-6 px-4 pt-1 pb-8">
      <h1 className="text-xl">{useSettingsName()}</h1>
      {settingsNav(admin).map((group) => {
        const label = groupLabel(t, group.label)
        const entries = group.entries.map((entry) =>
          entry.key === 'overview' ? { ...entry, to: paths.overview } : entry,
        )
        return (
          <section
            key={group.label ?? 'first'}
            aria-label={label ?? undefined}
            className="flex flex-col gap-2"
          >
            {label ? (
              <h2 className="px-1 text-sm font-semibold text-muted-foreground">{label}</h2>
            ) : null}
            <ul className="m-0 flex list-none flex-col overflow-hidden rounded-2xl border border-border bg-card p-0">
              {entries.map((entry) => {
                const Icon = entry.icon
                const mark = marks[entry.key]
                return (
                  <li key={entry.key} className="[&+&]:border-t [&+&]:border-border">
                    <Link
                      to={entry.to}
                      className="flex min-h-[60px] items-center gap-3.5 px-4 py-2.5"
                    >
                      <span className="inline-grid size-9 shrink-0 place-items-center rounded-[10px] bg-muted">
                        <Icon size={20} />
                      </span>
                      <span className="flex min-w-0 flex-1 flex-col">
                        <span className="text-[15px] font-semibold">{navLabel(t, entry.key)}</span>
                        <span className="text-cap text-muted-foreground">
                          {adminDescription(t, entry.key as Parameters<typeof adminDescription>[1])}
                        </span>
                      </span>
                      {mark ? (
                        <>
                          <span className="sr-only">{`, ${mark.sr}`}</span>
                          {mark.node}
                        </>
                      ) : null}
                      <ChevronRightIcon size={18} className="shrink-0 text-muted-foreground" />
                    </Link>
                  </li>
                )
              })}
            </ul>
          </section>
        )
      })}
    </div>
  )
}

/**
 * The settings and administration space: its own top bar ("Back to photos"
 * and the space's name; the bell and the avatar) and the list on the left.
 * Phones: `/settings` is the list; every page has a way back to it.
 */
export function SettingsShell() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const { pathname } = useLocation()
  const name = useSettingsName()
  // Beside the list, the content would be narrower than 560 px: the list goes above it.
  const stacked = useMediaQuery('(max-width: 811.98px)')
  const atList = pathname === paths.settings || pathname === `${paths.settings}/`
  return (
    <InSettings.Provider value={true}>
      <div className="relative flex min-h-[calc(100dvh-var(--acting-bar))] flex-col">
        <SkipLink />
        {desktop ? (
          <header className="pointer-events-none sticky top-(--acting-bar) z-30 flex items-center gap-3 px-5 py-3">
            <div
              aria-hidden="true"
              className="edge-fade-down pointer-events-none absolute inset-x-0 top-0 -bottom-7 -z-10"
            />
            <GlassCapsule className="pointer-events-auto">
              <Link
                to={paths.timeline}
                className="inline-flex h-11 items-center gap-2 rounded-full pr-4 pl-3 text-[14px] font-semibold whitespace-nowrap text-glass-foreground hover:bg-glass-hover"
              >
                <ArrowLeftIcon size={18} />
                {t('Back to photos')}
              </Link>
              <span aria-hidden="true" className="mx-1.5 h-6 w-px shrink-0 bg-glass-stroke" />
              <span className="inline-flex h-11 items-center gap-[9px] pr-4 pl-1.5 text-[15px] font-semibold whitespace-nowrap text-glass-foreground">
                <ProductMark size={28} />
                {name}
              </span>
            </GlassCapsule>
            <span className="flex-1" />
            <GlassCapsule className="pointer-events-auto">
              <NotificationBell />
              <AvatarMenu />
            </GlassCapsule>
          </header>
        ) : (
          <header className="pointer-events-none sticky top-(--acting-bar) z-30 flex min-h-[68px] items-center gap-2 px-3 pt-[max(10px,env(safe-area-inset-top))] pb-2.5">
            <div
              aria-hidden="true"
              className="edge-fade-down pointer-events-none absolute inset-x-0 top-0 -bottom-6 -z-10"
            />
            <Link
              to={atList ? paths.timeline : paths.settings}
              className="glass pointer-events-auto inline-flex h-12 items-center gap-0.5 rounded-full pr-4 pl-2 text-[15px] font-semibold"
            >
              <ChevronLeftIcon size={24} />
              {atList ? t('Photos') : t('Settings')}
            </Link>
            <span className="flex-1" />
            <AvatarMenu className="pointer-events-auto size-12" />
          </header>
        )}
        {desktop && stacked ? <SettingsList row /> : null}
        <div className="flex flex-1 items-start">
          {desktop && !stacked ? <SettingsList /> : null}
          <main
            id="main"
            tabIndex={-1}
            className="flex min-w-0 flex-1 flex-col pb-[calc(32px+env(safe-area-inset-bottom))]"
          >
            <ConnectionBanner />
            <Outlet />
          </main>
        </div>
      </div>
    </InSettings.Provider>
  )
}
