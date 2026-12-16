import {
  Fragment,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useReducer,
  useRef,
  useState,
  type ReactNode,
} from 'react'
import { useTranslation } from 'react-i18next'
import { Navigate, Outlet, useLocation, useSearchParams } from 'react-router'

import { useServerEvents } from '@/api/events'
import { BootSplash } from '@/components/shell/boot-frame'
import { useRouteFocus } from '@/components/shell/route-focus'
import { SkipLink } from '@/components/shell/skip-link'

import { BootHoldContext } from './boot-hold'
import { applyBootVariant, rememberSignedIn } from './boot-variant'
import { safeNext } from './next'
import { usePreferenceSync } from './preferences'

import { onUnauthenticated } from '@/api/client'
import { queryKeys, setupContinuesKey, useCurrentUser, useSession } from '@/api/queries'
import type { Session } from '@/api/types'
import { useQueryClient } from '@tanstack/react-query'
import { ProductMark } from '@/components/icons/product-mark'
import { AppShell } from '@/components/shell/app-shell'
import { Button } from '@/components/ui/button'
import { ErrorState } from '@/components/ui/states'
import { errorMessage } from '@/api/errors'
import { ForbiddenPage } from '@/features/system/status-pages'
import { ActingBar } from '@/features/acting/acting-bar'
import { UserChanges } from '@/features/acting/user-change'

/**
 * Goes to another page; until its code has loaded (nothing else is drawn
 * meanwhile), the boot frame as that page will look.
 */
function Redirect({ to, signedIn }: { to: string; signedIn: boolean }) {
  useLayoutEffect(() => applyBootVariant(to.split('?')[0] ?? to, signedIn), [to, signedIn])
  return (
    <>
      <Navigate to={to} replace />
      <BootSplash />
    </>
  )
}

/** Loads the session before anything else; shows a quiet error when the server is unreachable. */
export function SessionGate() {
  const { t } = useTranslation()
  const session = useSession()
  const client = useQueryClient()
  usePreferenceSync()
  // For the next first paint (theme-init.js): whether this browser is signed in.
  const state = session.data?.state
  useEffect(() => {
    if (state && state !== 'totp_required') rememberSignedIn(state)
  }, [state])
  useEffect(
    () =>
      onUnauthenticated(() => {
        void client.invalidateQueries({ queryKey: queryKeys.session })
      }),
    [client],
  )

  // The boot frame, kept (the same elements, nothing redrawn) until the
  // first page is drawn: under a layout that draws its bars first
  // (BootHoldContext), until its page comes; otherwise it goes before the
  // session's answer is painted.
  const [boot, setBoot] = useState(true)
  const holds = useRef(0)
  const hold = useCallback(() => {
    holds.current += 1
  }, [])
  // A release is counted, then looked at after the commit's effects (below):
  // a layout that holds again in the same commit (a remount) keeps the frame.
  const [released, countRelease] = useReducer((n: number) => n + 1, 0)
  const release = useCallback(() => {
    holds.current -= 1
    countRelease()
  }, [])
  const bootHold = useMemo(() => ({ shown: boot, hold, release }), [boot, hold, release])
  const settled = !session.isPending && !(session.isError && session.data === undefined)
  useLayoutEffect(() => {
    // After the children's: a layout that holds the frame has done so by now.
    if (boot && settled && holds.current <= 0) setBoot(false)
  }, [boot, settled, released])

  let content: ReactNode = null
  // Only when there is no session yet: a refetch that fails later (the server
  // restarting during an upgrade) leaves the page that is open in place.
  if (session.isError && session.data === undefined) {
    content = (
      <div className="grid min-h-dvh place-items-center px-4">
        <div className="flex w-full max-w-[460px] flex-col items-center gap-6">
          <ProductMark size={48} />
          <ErrorState
            as="h1"
            title={t("Can't reach Vault for iCloud")}
            details={errorMessage(t, session.error)}
            action={
              <Button size="sm" onClick={() => void session.refetch()}>
                {t('Try again')}
              </Button>
            }
          >
            {t(
              'The service may be restarting, or the network dropped for a moment. Try again shortly.',
            )}
          </ErrorState>
        </div>
      </div>
    )
  } else if (!session.isPending) {
    content = <Outlet />
  }
  return (
    <BootHoldContext.Provider value={bootHold}>
      {boot && !(session.isError && session.data === undefined) ? (
        <BootSplash under={settled} />
      ) : null}
      {/* Signing in as someone: the bar on every page, and what happens when it ends. */}
      {session.data?.state === 'authenticated' ? (
        <>
          <ActingBar />
          <UserChanges />
        </>
      ) : null}
      {content}
    </BootHoldContext.Provider>
  )
}

function where(session: Session, path: string): string | null {
  switch (session.state) {
    case 'setup_required':
      return '/setup'
    case 'anonymous':
      return path === '/' ? '/login' : `/login?next=${encodeURIComponent(path)}`
    case 'totp_required':
      return path === '/' ? '/login/totp' : `/login/totp?next=${encodeURIComponent(path)}`
    case 'authenticated':
      return null
  }
}

/** The signed-in part of the site. */
export function RequireAuth() {
  const { data } = useSession()
  const location = useLocation()
  if (!data) return null
  const path = `${location.pathname}${location.search}`
  const redirect = where(data, path)
  if (redirect) return <Redirect to={redirect} signedIn={false} />
  if (data.restriction) {
    // Something is due first (a new password, two-step verification).
    return (
      <Redirect
        to={path === '/' ? '/required' : `/required?next=${encodeURIComponent(path)}`}
        signedIn
      />
    )
  }
  // Drawn anew for another user (signing in as someone, going back): nothing drawn for
  // the previous one stays, not a list it loaded nor a page's own copy of it.
  return <AppShell key={data.user?.id} />
}

/**
 * Signed-in pages without the navigation (the link flow, freeing iCloud
 * space, an upgrade in progress): the same checks as RequireAuth, the event
 * stream, focus handling, and the page itself.
 */
export function RequireAuthFullPage() {
  const { data } = useSession()
  const location = useLocation()
  useServerEvents()
  useRouteFocus()
  if (!data) return null
  const path = `${location.pathname}${location.search}`
  const redirect = where(data, path)
  if (redirect) return <Redirect to={redirect} signedIn={false} />
  if (data.restriction) {
    return <Redirect to={`/required?next=${encodeURIComponent(path)}`} signedIn />
  }
  return (
    // Drawn anew for another user, as the shell (RequireAuth).
    <Fragment key={data.user?.id}>
      <SkipLink />
      <Outlet />
    </Fragment>
  )
}

/** The page for what is due first; signed-in only. It leaves by itself once done. */
export function SignedInOnly() {
  const { data } = useSession()
  const location = useLocation()
  if (!data) return null
  const redirect = where(data, `${location.pathname}${location.search}`)
  if (redirect) return <Redirect to={redirect} signedIn={false} />
  return <Outlet />
}

/** Pages for administrators (and the super administrator) only. */
export function RequireAdmin({ children }: { children?: ReactNode }) {
  const user = useCurrentUser()
  if (user.role !== 'admin' && user.role !== 'super_admin') return <ForbiddenPage />
  return children ?? <Outlet />
}

/** Sign-in pages: away from here once signed in, or when the site still needs setting up. */
export function SignedOutOnly({ step }: { step: 'password' | 'totp' }) {
  const { data } = useSession()
  const [params] = useSearchParams()
  if (!data) return null
  const next = safeNext(params.get('next'))
  if (data.state === 'setup_required') return <Redirect to="/setup" signedIn={false} />
  if (data.state === 'authenticated') return <Redirect to={next} signedIn />
  if (step === 'password' && data.state === 'totp_required') {
    return (
      <Redirect to={`/login/totp${params.size ? `?${params.toString()}` : ''}`} signedIn={false} />
    )
  }
  if (step === 'totp' && data.state === 'anonymous') {
    return <Redirect to={`/login${params.size ? `?${params.toString()}` : ''}`} signedIn={false} />
  }
  return <Outlet />
}

function setupContinues(): boolean {
  try {
    return window.sessionStorage.getItem(setupContinuesKey) === '1'
  } catch {
    return false
  }
}

/** Setup steps 1–2 only while the site has no administrator. */
export function SetupOnly() {
  const { data } = useSession()
  if (!data) return null
  if (data.state === 'authenticated' && setupContinues()) {
    // The first administrator was just created: on to step 3.
    return <Redirect to="/setup/totp" signedIn />
  }
  if (data.state !== 'setup_required') {
    const signedIn = data.state === 'authenticated'
    return <Redirect to={signedIn ? '/' : '/login'} signedIn={signedIn} />
  }
  return <Outlet />
}

/** Setup steps 3–4 continue signed in as the new super administrator. */
export function SetupSignedIn() {
  const { data } = useSession()
  if (!data) return null
  if (data.state === 'setup_required') return <Redirect to="/setup" signedIn={false} />
  if (data.state !== 'authenticated') return <Redirect to="/login" signedIn={false} />
  return <Outlet />
}
