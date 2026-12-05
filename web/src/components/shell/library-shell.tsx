import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useLayoutEffect,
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
import { useIdlePrefetch } from './idle-prefetch'
import { isNavCurrent, libraryNav, type NavEntry, type NavKey } from './nav-config'
import { NotificationBell } from './notification-center'
import { SkipLink } from './skip-link'
import { SyncStatus, useSyncOverview } from './sync-status'

import { useSeesFiles } from '@/api/files'
import { useAccounts } from '@/api/queries'
import { afterNextFrame, BootHoldContext, pageVisible } from '@/app/boot-hold'
import { rememberSeesFiles, sawFiles } from '@/app/boot-variant'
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
  /** Under the top bar, floating with it: a page's second toolbar (search filters, an album's tools). */
  below: HTMLElement | null
  /** Phone: the top right, in place of the avatar while a page puts something there. */
  phoneRight: HTMLElement | null
  /** Counts the pages' uses of the top right (the avatar steps aside while any). */
  takeRight: (delta: number) => void
}

const SlotContext = createContext<Slots>({
  search: null,
  phoneLeft: null,
  below: null,
  phoneRight: null,
  takeRight: () => undefined,
})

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

/** Puts `children` at the top right of a phone's screen, in place of the avatar. */
export function PhoneTopRight({ children }: { children: ReactNode }) {
  const { phoneRight, takeRight } = useContext(SlotContext)
  useEffect(() => {
    takeRight(1)
    return () => takeRight(-1)
  }, [takeRight])
  return phoneRight ? createPortal(children, phoneRight) : null
}

/**
 * Puts a page's second toolbar under the top bar: it stays with the top bar
 * while the content scrolls under both (desktops and phones).
 */
export function BelowTopBar({ children }: { children: ReactNode }) {
  const slot = useContext(SlotContext).below
  return slot ? createPortal(children, slot) : null
}

/** The slot under the top bar's row: the toolbar in it takes pointer events, the gaps do not. */
function BelowSlot({ setSlot }: { setSlot: (el: HTMLElement | null) => void }) {
  return <div ref={setSlot} className="pointer-events-none flex min-w-0 flex-col empty:hidden" />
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

/**
 * The navigation, drawn before the accounts are known: with Files when
 * the user saw it last time (or without, when they did not), else with
 * its place kept (`reserved`) until the accounts say. In the common case
 * nothing changes when they arrive; only a real change moves anything.
 */
function useLibraryNav(): { nav: readonly NavEntry[]; reserved: boolean } {
  const files = useSeesFiles()
  const known = useAccounts().data !== undefined
  const [saw] = useState(sawFiles)
  if (known || saw !== null) return { nav: libraryNav(known ? files : !!saw), reserved: false }
  return { nav: libraryNav(true), reserved: true }
}

/** The sync status's place while the accounts are not known yet (an icon button's size). */
function SyncPlace() {
  return <span aria-hidden="true" className="size-11 shrink-0" />
}

/** The plain search field of the top bar: searching opens the search page with the words. */
/** From the files pages, a search starts on files (docs/api/library.md, "Search scope"). */
function fromFiles(pathname: string): boolean {
  return pathname === paths.files || pathname.startsWith(`${paths.files}/`)
}

function SearchField() {
  const { t } = useTranslation()
  const files = useSeesFiles()
  const { pathname } = useLocation()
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
        const query = new URLSearchParams(q ? { q } : {})
        if (files && fromFiles(pathname)) query.set('scope', 'files')
        const text = query.toString()
        void navigate(text ? `${paths.search}?${text}` : paths.search)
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
        placeholder={
          files
            ? t('Search photos, albums, places and files')
            : t('Search photos, albums, places, cameras')
        }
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
 * mark, the search field, and the sync status, the bell and the avatar. The content scrolls
 * under them; a short fade, not a blur, keeps their edges readable.
 */
function TopZone({
  setSearchSlot,
  setBelowSlot,
}: {
  setSearchSlot: (el: HTMLElement | null) => void
  setBelowSlot: (el: HTMLElement | null) => void
}) {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  const narrow = useMediaQuery('(max-width: 1099.98px)')
  const { nav, reserved } = useLibraryNav()
  const accountsPending = useAccounts().isPending
  const onSearchPage = pathname === paths.search
  return (
    <header className="pointer-events-none sticky top-(--acting-bar) z-30 flex flex-col gap-2.5 px-5 py-3">
      <div
        aria-hidden="true"
        className="edge-fade-down pointer-events-none absolute inset-x-0 top-0 -bottom-7 -z-10"
      />
      <div className="pointer-events-none flex items-center gap-3">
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
              {nav.map((entry) => {
                const Icon = entry.icon
                if (reserved && entry.key === 'files') {
                  return (
                    <span
                      key={entry.key}
                      aria-hidden="true"
                      className={cn(capTabClass, 'invisible')}
                    >
                      <Icon />
                      {navLabel(t, entry.key)}
                    </span>
                  )
                }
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
        <GlassCapsule className="pointer-events-auto relative z-20 min-w-[176px] flex-[0_1_480px] min-[800px]:min-w-[200px] p-0 focus-within:outline-2 focus-within:outline-offset-2 focus-within:outline-ring">
          {onSearchPage ? (
            <div ref={setSearchSlot} className="flex min-w-0 flex-1 items-center" />
          ) : (
            <SearchField />
          )}
        </GlassCapsule>
        <div className="pointer-events-none flex flex-[1_0_auto] justify-end">
          <GlassCapsule className="pointer-events-auto" data-glass-capsule="">
            {accountsPending ? <SyncPlace /> : <SyncStatus />}
            <NotificationBell />
            <AvatarMenu />
          </GlassCapsule>
        </div>
      </div>
      <BelowSlot setSlot={setBelowSlot} />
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
  const { nav, reserved } = useLibraryNav()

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
            {nav.map((entry) => {
              const Icon = entry.icon
              const tabClass =
                'ni-host flex h-14 min-w-14 flex-1 flex-col items-center justify-center gap-0.5 rounded-full text-[12px] leading-4 font-semibold text-glass-foreground'
              if (reserved && entry.key === 'files') {
                return (
                  <span key={entry.key} aria-hidden="true" className={cn(tabClass, 'invisible')}>
                    <Icon size={24} />
                    {navLabel(t, entry.key)}
                  </span>
                )
              }
              return (
                <Link
                  key={entry.key}
                  to={entry.to}
                  aria-current={isNavCurrent(entry, pathname) ? 'page' : undefined}
                  onClick={() => tap(entry.key)}
                  onAnimationEnd={finished}
                  className={cn(
                    tabClass,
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
          to={fromFiles(pathname) && nav.length > 2 ? `${paths.search}?scope=files` : paths.search}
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
 * The phone's top right: the sync status and the avatar in one capsule, or
 * the avatar alone for someone who sees no iCloud account.
 */
function PhoneCorner() {
  const sync = useSyncOverview()
  // Until the accounts are known, the sync status's place is kept.
  const pending = useAccounts().isPending
  if (!pending && !sync?.visible) return <AvatarMenu className="pointer-events-auto size-12" />
  return (
    <GlassCapsule className="pointer-events-auto h-12 p-0.5" data-glass-capsule="">
      {pending ? <SyncPlace /> : <SyncStatus />}
      <AvatarMenu bare />
    </GlassCapsule>
  )
}

/** Whether a page has been drawn since the site started (see useBarsFirst). */
let pageDrawn = false

/**
 * The first page after the boot frame is drawn a frame after the bars: the
 * top bar (or the phone's corner and tab bar) is on screen and usable as
 * soon as the session is known, over the boot frame's sheet, and the page
 * fills in after. Only over the boot frame (not after signing in, say, when
 * there is none to show meanwhile) and only in a visible tab; later pages
 * are drawn at once.
 */
function useBarsFirst(): boolean {
  const { shown, hold, release } = useContext(BootHoldContext)
  const [page, setPage] = useState(() => pageDrawn || !shown || !pageVisible())
  useLayoutEffect(() => {
    if (page) {
      pageDrawn = true
      return
    }
    hold()
    const cancel = afterNextFrame(() => setPage(true))
    return () => {
      cancel()
      release()
    }
  }, [page, hold, release])
  return page
}

/**
 * The layout of the photo pages (timeline, albums, search, the vault's
 * lists). Desktops: the floating top bar. Phones: the avatar at the top
 * right (a page may put its own control at the top left) and the floating
 * tab bar at the bottom. No side list anywhere.
 */
export function LibraryShell() {
  const desktop = useIsDesktop()
  const { pathname } = useLocation()
  useIdlePrefetch()
  const page = useBarsFirst()
  // For the next first bars: whether this user sees Files.
  const accountsKnown = useAccounts().data !== undefined
  const files = useSeesFiles()
  useEffect(() => {
    if (accountsKnown) rememberSeesFiles(files)
  }, [accountsKnown, files])
  const [search, setSearch] = useState<HTMLElement | null>(null)
  const [phoneLeft, setPhoneLeft] = useState<HTMLElement | null>(null)
  const [below, setBelow] = useState<HTMLElement | null>(null)
  const [phoneRight, setPhoneRight] = useState<HTMLElement | null>(null)
  const [rightTaken, setRightTaken] = useState(0)
  const takeRight = useCallback((delta: number) => setRightTaken((n) => n + delta), [])
  // Searching on a phone, the field and its Cancel take the whole row.
  const searching = pathname === paths.search
  return (
    <SlotContext.Provider value={{ search, phoneLeft, below, phoneRight, takeRight }}>
      <div className="relative flex min-h-[calc(100dvh-var(--acting-bar))] flex-col">
        <SkipLink />
        {desktop ? (
          <TopZone setSearchSlot={setSearch} setBelowSlot={setBelow} />
        ) : (
          <header className="pointer-events-none sticky top-(--acting-bar) z-30 flex flex-col gap-2 px-3 pt-[max(10px,env(safe-area-inset-top))] pb-2.5">
            <div
              aria-hidden="true"
              className="edge-fade-down pointer-events-none absolute inset-x-0 top-0 -bottom-6 -z-10"
            />
            <div className="pointer-events-none relative z-20 flex min-h-12 items-center gap-2">
              <div
                ref={setPhoneLeft}
                className="pointer-events-auto flex min-w-0 flex-1 items-center gap-2"
              />
              <div
                ref={setPhoneRight}
                className="pointer-events-auto flex shrink-0 items-center gap-2 empty:hidden"
              />
              {searching || rightTaken > 0 ? null : <PhoneCorner />}
            </div>
            <BelowSlot setSlot={setBelow} />
          </header>
        )}
        <main
          id="main"
          tabIndex={-1}
          className="flex min-w-0 flex-1 flex-col pb-[calc(108px+env(safe-area-inset-bottom))] md:pb-0"
        >
          <ConnectionBanner />
          {page ? <Outlet /> : null}
        </main>
        {desktop ? null : <Dock />}
      </div>
    </SlotContext.Provider>
  )
}
