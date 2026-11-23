import { useRef, useState, type AnimationEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation } from 'react-router'

import { isNavCurrent, mainNav, type NavKey } from './nav-config'

import { useNeedsActionCount } from '@/api/queries'
import { Count } from '@/components/ui/badge'
import { navLabel } from '@/i18n/labels'
import { formatNumber } from '@/lib/format'
import { usePrefersReducedMotion } from '@/lib/hooks'
import { cn } from '@/lib/utils'

/**
 * The phone tab bar: Photos, Albums, Search, Me. There is no hover on a
 * phone, so tapping a tab plays its icon once: `is-tapped` is added on the
 * tap and removed when the last moving part finishes (with a timeout as a
 * fallback, and never under reduced motion).
 */
export function TabBar({ className }: { className?: string }) {
  const { t } = useTranslation()
  const { pathname } = useLocation()
  const count = useNeedsActionCount()
  const reduced = usePrefersReducedMotion()
  const [tapped, setTapped] = useState<NavKey | null>(null)
  const fallback = useRef<number | undefined>(undefined)

  function tap(key: NavKey) {
    if (reduced) return
    window.clearTimeout(fallback.current)
    // Restart the motion when the same tab is tapped again.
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

  return (
    <nav
      aria-label={t('Tabs')}
      className={cn(
        'tabbar grid grid-cols-4 border-t border-border bg-card px-2 pb-[max(22px,env(safe-area-inset-bottom))]',
        className,
      )}
    >
      {mainNav.map((entry) => {
        const Icon = entry.icon
        const withCount = entry.key === 'me' && count > 0
        return (
          <Link
            key={entry.key}
            to={entry.to}
            aria-current={isNavCurrent(entry, pathname, true) ? 'page' : undefined}
            onClick={() => tap(entry.key)}
            onAnimationEnd={finished}
            aria-label={
              withCount
                ? t('Me, {count} notifications', {
                    defaultValue_one: 'Me, {count} notification',
                    count,
                  })
                : undefined
            }
            className={cn(
              'relative flex h-14 flex-col items-center justify-center gap-0.5 text-[12px] font-medium text-faint-foreground',
              'aria-[current=page]:font-semibold aria-[current=page]:text-primary',
              tapped === entry.key && 'is-tapped',
            )}
          >
            <Icon size={24} />
            {navLabel(t, entry.key)}
            {withCount ? (
              // The number is drawn by CSS: the link's name already says it, and
              // as text it would run into the label ("Me3") for voice control.
              <Count
                aria-hidden="true"
                data-count={formatNumber(count)}
                className="absolute top-1 left-[calc(50%+6px)] h-[18px] min-w-[18px] text-[11px] before:content-[attr(data-count)]"
              />
            ) : null}
          </Link>
        )
      })}
    </nav>
  )
}
