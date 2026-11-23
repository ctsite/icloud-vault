import { useEffect, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Navigate, Outlet, useLocation, useSearchParams } from 'react-router'

import { useServerEvents } from '@/api/events'
import { useRouteFocus } from '@/components/shell/route-focus'
import { SkipLink } from '@/components/shell/skip-link'

import { useForgetPreviousUser } from './forget-previous-user'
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

/** An empty page with a status for screen readers, while the session or the first page loads. */
export function BootSplash() {
  const { t } = useTranslation()
  return (
    <div role="status" className="grid min-h-dvh place-items-center">
      <span className="sr-only">{t('Loading…')}</span>
    </div>
  )
}

/** Loads the session before anything else; shows a quiet error when the server is unreachable. */
export function SessionGate() {
  const { t } = useTranslation()
  const session = useSession()
  const client = useQueryClient()
  usePreferenceSync()
  useForgetPreviousUser(session.data?.user?.id ?? null)
  useEffect(
    () =>
      onUnauthenticated(() => {
        void client.invalidateQueries({ queryKey: queryKeys.session })
      }),
    [client],
  )
  if (session.isPending) return <BootSplash />
  // Only when there is no session yet: a refetch that fails later (the server
  // restarting during an upgrade) leaves the page that is open in place.
  if (session.isError && session.data === undefined) {
    return (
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
  }
  return <Outlet />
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
  if (redirect) return <Navigate to={redirect} replace />
  if (data.restriction) {
    // Something is due first (a new password, two-step verification).
    return (
      <Navigate
        to={path === '/' ? '/required' : `/required?next=${encodeURIComponent(path)}`}
        replace
      />
    )
  }
  return <AppShell />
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
  if (redirect) return <Navigate to={redirect} replace />
  if (data.restriction)
    return <Navigate to={`/required?next=${encodeURIComponent(path)}`} replace />
  return (
    <>
      <SkipLink />
      <Outlet />
    </>
  )
}

/** The page for what is due first; signed-in only. It leaves by itself once done. */
export function SignedInOnly() {
  const { data } = useSession()
  const location = useLocation()
  if (!data) return null
  const redirect = where(data, `${location.pathname}${location.search}`)
  if (redirect) return <Navigate to={redirect} replace />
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
  if (data.state === 'setup_required') return <Navigate to="/setup" replace />
  if (data.state === 'authenticated') return <Navigate to={next} replace />
  if (step === 'password' && data.state === 'totp_required') {
    return <Navigate to={`/login/totp${params.size ? `?${params.toString()}` : ''}`} replace />
  }
  if (step === 'totp' && data.state === 'anonymous') {
    return <Navigate to={`/login${params.size ? `?${params.toString()}` : ''}`} replace />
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
    return <Navigate to="/setup/totp" replace />
  }
  if (data.state !== 'setup_required') {
    return <Navigate to={data.state === 'authenticated' ? '/' : '/login'} replace />
  }
  return <Outlet />
}

/** Setup steps 3–4 continue signed in as the new super administrator. */
export function SetupSignedIn() {
  const { data } = useSession()
  if (!data) return null
  if (data.state === 'setup_required') return <Navigate to="/setup" replace />
  if (data.state !== 'authenticated') return <Navigate to="/login" replace />
  return <Outlet />
}
