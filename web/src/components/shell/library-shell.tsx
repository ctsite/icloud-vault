import {
  createContext,
  useContext,
  useEffect,
  useRef,
  useState,
  type AnimationEvent,
  type ReactNode,
} from 'react'
import { createPortal } from 'react-dom'
import { useTranslation } from 'react-i18next'
import { Link, Outlet, useLocation, useNavigate } from 'react-router'

import { AvatarMenu } from './avatar-menu'
import { ConnectionBanner } from './connection-banner'
import { isNavCurrent, libraryNav, type NavKey } from './nav-config'
import { NotificationBell } from './notification-center'
import { SkipLink } from './skip-link'

import { paths } from '@/app/paths'
import { SearchIcon } from '@/components/icons/icons'
import { NavSearchIcon } from '@/components/icons/nav-icons'
import { ProductMark } from '@/components/icons/product-mark'
import { productName } from '@/i18n'
import { navLabel } from '@/i18n/labels'
import { useIsDesktop, useMediaQuery, usePrefersReducedMotion } from '@/lib/hooks'
import { cn } from '@/lib/utils'

/** Places in the floating bars that a page may fill (the search page's own field, the phone's date). */
interface Slots {
  /** Desktop: where the search field goes in the top bar. */
  search: HTMLElement | null
  /** Phone: the top left (the timeline's year and month, or a way back). */
  phoneLeft: HTMLElement | null
}

const SlotContext = createContext<Slots>({ search: null, phoneLeft: null })

/** Puts `children` into the top bar's search place instead of the plain field (desktop). */
export function TopSearch({ children }: { children: ReactNode }) {
  const slot = useContext(SlotContext).search
  return slot ? createPortal(children, slot) : null
}

/** Puts `children` at the top left of a phone's screen, beside the avatar. */
export function PhoneTopLeft({ children }: { children: ReactNode }) {
  const slot = useContext(SlotContext).phoneLeft
  return slot ? createPortal(children, slot) : null
}

/** A capsule of regular glass that holds a group of controls (one blur per group). */
export function GlassCapsule({ className, children, ...props }: React.ComponentProps<'div'>) {
  return (
    <div
      className={cn(
        'glass inline-flex h-[52px] items-center gap-0.5 rounded-full p-[3px]',
        className,
      )}
      {...props}
    >
      {children}
    </div>
  )
}

const capTabClass = cn(
  'ni-host inline-flex h-11 items-center gap-2 rounded-full pr-4 pl-[13px] text-[14.5px] font-semibold whitespace-nowrap text-glass-foreground',
  'hover:bg-glass-hover',
  'aria-[current=page]:bg-glass-selected aria-[current=page]:text-glass-selected-foreground aria-[current=page]:shadow-e1',
)

/** The plain search field of the top bar: searching opens the search page with the words. */
function SearchField() {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const input = useRef<HTMLInputElement>(null)
  useEffect(() => {
    // `/` puts the cursor in the search field, as on many sites.
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== '/' || event.metaKey || event.ctrlKey || event.altKey) return
      const target = event.target as HTMLElement | null
      if (target?.closest('input, textarea, select, [contenteditable="true"]')) return
      event.preventDefault()
      input.current?.focus()
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [])
  return (
    <form
      role="search"
      className="flex min-w-0 flex-1 items-center gap-2.5 pr-1.5 pl-[18px]"
      onSubmit={(e) => {
        e.preventDefault()
        const q = input.current?.value.trim() ?? ''
        void navigate(q ? `${paths.search}?${new URLSearchParams({ q }).toString()}` : paths.search)
      }}
    >
      <label htmlFor="top-search" className="sr-only">
        {t('Search')}
      </label>
      <SearchIcon className="shrink-0 text-glass-muted-foreground" />
      <input
        ref={input}
        id="top-search"
        name="q"
        type="search"
        placeholder={t('Search photos, albums, places, cameras')}
        className="h-11 min-w-0 flex-1 border-0 bg-transparent p-0 text-[15px] text-glass-foreground outline-none placeholder:text-glass-muted-foreground"
      />
      <kbd
        aria-hidden="true"
        className="mr-2.5 inline-grid h-6 min-w-6 place-items-center rounded-[7px] border border-glass-stroke px-1.5 font-mono text-[12px] leading-none text-glass-muted-foreground"
      >
        /
      </kbd>
    </form>
  )
}

/**
 * The top of the photo pages on desktops: three groups of glass floating
 * over the content (no bar, no line): the navigation with the product's
 * mark, the search field, and the bell with the avatar. The content scrolls
 * under them; a short fade, not a blur, keeps their edges readable.
 */
function TopZone({ setSearchSlot }: { setSearchSlot: (el: HTMLElement | null) => void }) {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  const narrow = useMediaQuery('(max-width: 1099.98px)')
  const onSearchPage = pathname === paths.search
  return (
    <header className="pointer-events-none sticky top-0 z-30 flex items-center gap-3 px-5 py-3">
      <div
        aria-hidden="true"
        className="edge-fade-down pointer-events-none absolute inset-x-0 top-0 -bottom-7 -z-10"
      />
      <div className="pointer-events-none flex flex-[1_0_auto]">
        <GlassCapsule className="pointer-events-auto">
          <Link
            to={paths.timeline}
            aria-label={narrow ? productName : undefined}
            className="inline-flex h-11 items-center gap-[9px] rounded-full pr-2 pl-[9px] text-[15px] font-semibold whitespace-nowrap text-glass-foreground"
          >
            <ProductMark size={28} />
            {narrow ? null : <span>{productName}</span>}
          </Link>
          <span aria-hidden="true" className="mx-1.5 h-6 w-px shrink-0 bg-glass-stroke" />
          <nav aria-label={t('Main')} className="flex gap-0.5">
            {libraryNav.map((entry) => {
              const Icon = entry.icon
              return (
                <Link
                  key={entry.key}
                  to={entry.to}
                  aria-current={isNavCurrent(entry, pathname) ? 'page' : undefined}
                  className={capTabClass}
                >
                  <Icon />
                  {navLabel(t, entry.key)}
                </Link>
              )
            })}
          </nav>
        </GlassCapsule>
      </div>
      <GlassCapsule className="pointer-events-auto min-w-[200px] flex-[0_1_480px] p-0 focus-within:outline-2 focus-within:outline-offset-2 focus-within:outline-ring">
        {onSearchPage ? (
          <div ref={setSearchSlot} className="flex min-w-0 flex-1 items-center" />
        ) : (
          <SearchField />
        )}
      </GlassCapsule>
      <div className="pointer-events-none flex flex-[1_0_auto] justify-end">
        <GlassCapsule className="pointer-events-auto">
          <NotificationBell />
          <AvatarMenu />
        </GlassCapsule>
      </div>
    </header>
  )
}

/**
 * The phone's tab bar: a glass capsule floating at the bottom (Photos,
 * Albums, and Files when it exists) with a round search button beside it.
 * It steps aside while items are being selected (the selection bar takes
 * its place). Tapping a tab plays its icon once (no hover on phones).
 */
function Dock() {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  const reduced = usePrefersReducedMotion()
  const [tapped, setTapped] = useState<NavKey | null>(null)
  const fallback = useRef<number | undefined>(undefined)

  function tap(key: NavKey) {
    if (reduced) return
    window.clearTimeout(fallback.current)
    setTapped(null)
    requestAnimationFrame(() => setTapped(key))
    fallback.current = window.setTimeout(() => setTapped(null), 700)
  }

  function finished(event: AnimationEvent<HTMLAnchorElement>) {
    const link = event.currentTarget
    window.requestAnimationFrame(() => {
      // jsdom has no Web Animations API; browsers do.
      const running =
        'getAnimations' in link &&
        link.getAnimations({ subtree: true }).some((a) => a.playState === 'running')
      if (!running) setTapped(null)
    })
  }

  const search = pathname === paths.search
  return (
    <>
      <div
        aria-hidden="true"
        className="dock-part edge-fade-up pointer-events-none fixed inset-x-0 bottom-0 z-[29] h-[120px]"
      />
      <nav
        aria-label={t('Tabs')}
        className="dock-part fixed inset-x-3 bottom-[max(22px,env(safe-area-inset-bottom))] z-30 flex items-center gap-2.5"
      >
        <div className="flex-1">
          <GlassCapsule className="flex h-16 w-full p-1">
            {libraryNav.map((entry) => {
              const Icon = entry.icon
              return (
                <Link
                  key={entry.key}
                  to={entry.to}
                  aria-current={isNavCurrent(entry, pathname) ? 'page' : undefined}
                  onClick={() => tap(entry.key)}
                  onAnimationEnd={finished}
                  className={cn(
                    'ni-host flex h-14 min-w-14 flex-1 flex-col items-center justify-center gap-0.5 rounded-full text-[12px] leading-4 font-semibold text-glass-foreground',
                    'aria-[current=page]:bg-glass-selected aria-[current=page]:text-glass-selected-foreground aria-[current=page]:shadow-e1',
                    tapped === entry.key && 'is-tapped',
                  )}
                >
                  <Icon size={24} />
                  {navLabel(t, entry.key)}
                </Link>
              )
            })}
          </GlassCapsule>
        </div>
        <Link
          to={paths.search}
          aria-label={t('Search')}
          aria-current={search ? 'page' : undefined}
          onClick={() => tap('search')}
          onAnimationEnd={finished}
          className={cn(
            'glass ni-host grid size-16 shrink-0 place-items-center rounded-full',
            'aria-[current=page]:text-glass-selected-foreground',
            tapped === 'search' && 'is-tapped',
          )}
        >
          <NavSearchIcon size={24} />
        </Link>
      </nav>
    </>
  )
}

/**
 * The layout of the photo pages (timeline, albums, search, the vault's
 * lists). Desktops: the floating top bar. Phones: the avatar at the top
 * right (a page may put its own control at the top left) and the floating
 * tab bar at the bottom. No side list anywhere.
 */
export function LibraryShell() {
  const desktop = useIsDesktop()
  const [search, setSearch] = useState<HTMLElement | null>(null)
  const [phoneLeft, setPhoneLeft] = useState<HTMLElement | null>(null)
  return (
    <SlotContext.Provider value={{ search, phoneLeft }}>
      <div className="relative flex min-h-dvh flex-col">
        <SkipLink />
        {desktop ? (
          <TopZone setSearchSlot={setSearch} />
        ) : (
          <header className="pointer-events-none sticky top-0 z-30 flex min-h-[68px] items-center gap-2 px-3 pt-[max(10px,env(safe-area-inset-top))] pb-2.5">
            <div
              aria-hidden="true"
              className="edge-fade-down pointer-events-none absolute inset-x-0 top-0 -bottom-6 -z-10"
            />
            <div
              ref={setPhoneLeft}
              className="pointer-events-auto flex min-w-0 flex-1 items-center gap-2"
            />
            <AvatarMenu className="pointer-events-auto size-12" />
          </header>
        )}
        <main
          id="main"
          tabIndex={-1}
          className="flex min-w-0 flex-1 flex-col pb-[calc(108px+env(safe-area-inset-bottom))] md:pb-0"
        >
          <ConnectionBanner />
          <Outlet />
        </main>
        {desktop ? null : <Dock />}
      </div>
    </SlotContext.Provider>
  )
}
