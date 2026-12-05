import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { activeNow, browserLabel, orderSessions, type DescribedSession } from './sessions'
import type { DeviceKind } from './user-agent'

import { errorMessage } from '@/api/errors'
import {
  alreadySignedOut,
  useRevokeOtherSessions,
  useRevokeSession,
  useSessions,
} from '@/api/personal'
import { ChevronRightIcon, LaptopIcon, PhoneIcon, TabletIcon } from '@/components/icons/icons'
import { PageBody, PageHeader } from '@/components/shell/page'
import { Alert } from '@/components/ui/alert'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { ConfirmDialog } from '@/components/ui/dialog'
import { ErrorState, Skeleton } from '@/components/ui/states'
import { toast } from '@/components/ui/toast'
import { formatWhen } from '@/lib/format'
import { paths } from '@/app/paths'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'
import { useActing } from '@/features/acting/acting'
import { ActingBlock } from '@/features/acting/unavailable'

function DeviceIcon({ device }: { device: DeviceKind }) {
  if (device === 'phone') return <PhoneIcon />
  if (device === 'tablet') return <TabletIcon />
  return <LaptopIcon />
}

/** The address and the times of a session, for its row and its dialog. */
function SessionFacts({ session, id }: { session: DescribedSession; id?: string }) {
  const { t } = useTranslation()
  const used = activeNow(session)
    ? t('Active now')
    : t('Last active: {when}', { when: formatWhen(session.lastSeenAt) })
  const lines = [
    [session.ip, used].filter((part): part is string => !!part),
    [
      t('Signed in: {when}', { when: formatWhen(session.createdAt) }),
      t('Expires: {when}', { when: formatWhen(session.expiresAt) }),
    ],
  ]
  return (
    <span id={id} className="flex flex-col text-cap text-muted-foreground tabular-nums">
      {lines.map((line, index) => (
        <span key={index} className="flex flex-wrap gap-x-1.5">
          {line.map((part, at) => (
            <span key={part} className="flex gap-x-1.5">
              {at > 0 ? <span aria-hidden="true">·</span> : null}
              <span>{part}</span>
            </span>
          ))}
        </span>
      ))}
    </span>
  )
}

function SessionRow({
  session,
  onSignOut,
}: {
  session: DescribedSession
  onSignOut: (session: DescribedSession) => void
}) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const factsId = useId()
  const label = browserLabel(t, session.info)
  const button = session.current ? null : (
    <Button
      variant="danger-ghost"
      size={desktop ? 'sm' : 'default'}
      className={cn(desktop ? 'mt-0.5' : '-ml-4 h-11 self-start')}
      aria-label={t('Sign out {browser}', { browser: label })}
      aria-describedby={factsId}
      onClick={() => onSignOut(session)}
    >
      {t('Sign out')}
    </Button>
  )
  return (
    <li className="flex items-start gap-3.5 px-4 py-3.5 [&+&]:border-t [&+&]:border-border">
      <span className="grid size-10 shrink-0 place-items-center rounded-[10px] bg-muted text-muted-foreground">
        <DeviceIcon device={session.info.device} />
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <p className="flex flex-wrap items-center gap-x-2 gap-y-1">
          <span className="font-semibold break-words">{label}</span>
          {session.current ? <Badge variant="brand">{t('This browser')}</Badge> : null}
        </p>
        <SessionFacts session={session} id={factsId} />
        {session.info.browser === null && session.userAgent ? (
          <p className="text-cap break-all text-faint-foreground mono">{session.userAgent}</p>
        ) : null}
        {desktop ? null : button}
      </div>
      {desktop ? button : null}
    </li>
  )
}

function SignOutOneDialog({
  session,
  onClose,
}: {
  session: DescribedSession | null
  onClose: () => void
}) {
  const { t } = useTranslation()
  const revoke = useRevokeSession()
  // Keep showing the browser while the dialog closes.
  const [shown, setShown] = useState(session)
  if (session && session !== shown) setShown(session)
  const target = session ?? shown
  const label = target ? browserLabel(t, target.info) : ''
  const failed = revoke.isError && !alreadySignedOut(revoke.error)
  const close = () => {
    revoke.reset()
    onClose()
  }
  return (
    <ConfirmDialog
      open={session !== null}
      onOpenChange={(open) => {
        if (!open) close()
      }}
      title={t('Sign out {browser}?', { browser: label })}
      description={t(
        "That browser has to sign in again to see your photos. If you don't recognise it, change your password as well.",
      )}
      confirmLabel={t('Sign out')}
      pending={revoke.isPending}
      onConfirm={() => {
        if (!session) return
        revoke.mutate(session.id, {
          onSuccess: () => {
            toast({ title: t('Signed out {browser}', { browser: label }) })
            close()
          },
          onError: (error) => {
            // Already gone (it expired, or was signed out elsewhere): that is what was wanted.
            if (!alreadySignedOut(error)) return
            toast({ title: t('{browser} was already signed out', { browser: label }) })
            close()
          },
        })
      }}
    >
      {target ? (
        <div className="flex flex-col gap-3">
          <div className="flex items-start gap-3 rounded-lg bg-muted px-3.5 py-3">
            <span className="mt-0.5 text-muted-foreground">
              <DeviceIcon device={target.info.device} />
            </span>
            <span className="flex min-w-0 flex-col">
              <span className="text-sm font-semibold">{label}</span>
              <SessionFacts session={target} />
            </span>
          </div>
          {failed ? (
            <Alert tone="err" role="alert">
              <span>{errorMessage(t, revoke.error)}</span>
            </Alert>
          ) : null}
        </div>
      ) : null}
    </ConfirmDialog>
  )
}

function SignOutOthersDialog({
  open,
  others,
  onOpenChange,
}: {
  open: boolean
  others: number
  onOpenChange: (open: boolean) => void
}) {
  const { t } = useTranslation()
  const revoke = useRevokeOtherSessions()
  return (
    <ConfirmDialog
      open={open}
      onOpenChange={(next) => {
        if (!next) revoke.reset()
        onOpenChange(next)
      }}
      title={t('Sign out of every other browser?')}
      description={t(
        'Every other browser signed in as you is signed out. This one stays signed in.',
      )}
      confirmLabel={t('Sign out of every other browser')}
      pending={revoke.isPending}
      onConfirm={() =>
        revoke.mutate(undefined, {
          onSuccess: ({ count }) => {
            toast({
              title: t('Signed out of {count} other browsers', {
                count,
                defaultValue_one: 'Signed out of {count} other browser',
              }),
            })
            revoke.reset()
            onOpenChange(false)
          },
        })
      }
    >
      <div className="flex flex-col gap-3">
        <p className="text-sm">
          {t('{count} browsers will have to sign in again.', {
            count: others,
            defaultValue_one: '{count} browser will have to sign in again.',
          })}
        </p>
        {revoke.isError ? (
          <Alert tone="err" role="alert">
            <span>{errorMessage(t, revoke.error)}</span>
          </Alert>
        ) : null}
      </div>
    </ConfirmDialog>
  )
}

/** The browsers signed in as this user (`/settings/security/sessions`): sign out one, or every other. */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const acting = useActing()
  // Unavailable while signed in as someone (`403 auth.impersonating`).
  const sessions = useSessions(!acting)
  const [signingOut, setSigningOut] = useState<DescribedSession | null>(null)
  const [othersOpen, setOthersOpen] = useState(false)
  const title = t('Signed-in browsers')
  const items = sessions.data ? orderSessions(sessions.data.items) : []
  const others = items.filter((s) => !s.current).length

  let body
  if (acting) {
    body = (
      <ActingBlock
        title={t("While signed in as {name}, this can't be seen or changed", {
          name: acting.person.displayName,
        })}
      >
        <p>
          {t(
            'It is their password, passkeys, two-step verification and recovery codes, and the browsers they are signed in on. Only they see it, signed in themself.',
          )}
        </p>
      </ActingBlock>
    )
  } else if (sessions.isError) {
    body = (
      <ErrorState
        as="h2"
        title={t("The browsers couldn't be loaded")}
        action={
          <Button size="sm" onClick={() => void sessions.refetch()}>
            {t('Try again')}
          </Button>
        }
      >
        {errorMessage(t, sessions.error)}
      </ErrorState>
    )
  } else if (sessions.isPending) {
    body = (
      <div aria-busy="true" className="overflow-hidden rounded-xl border border-border bg-card">
        <span className="sr-only">{t('Loading…')}</span>
        {[0, 1, 2].map((key) => (
          <div key={key} className="flex gap-3.5 px-4 py-3.5 [&+&]:border-t [&+&]:border-border">
            <Skeleton className="size-10 shrink-0 rounded-[10px]" />
            <div className="flex flex-1 flex-col gap-2 pt-0.5">
              <Skeleton className="h-4 w-40 max-w-full" />
              <Skeleton className="h-3 w-56 max-w-full" />
              <Skeleton className="h-3 w-48 max-w-full" />
            </div>
          </div>
        ))}
      </div>
    )
  } else {
    body = (
      <>
        <ul
          aria-label={title}
          className="m-0 list-none overflow-hidden rounded-xl border border-border bg-card p-0"
        >
          {items.map((session) => (
            <SessionRow key={session.id} session={session} onSignOut={setSigningOut} />
          ))}
        </ul>
        <div className="flex flex-col gap-3 md:flex-row md:items-center md:gap-4">
          <p className="flex-1 px-1 text-sm text-muted-foreground">
            {others === 0
              ? t("You're not signed in on any other browser.")
              : t('To sign out of this browser, use Sign out.')}
          </p>
          {others > 0 ? (
            <Button
              block={!desktop}
              className={cn(!desktop && 'h-12')}
              onClick={() => setOthersOpen(true)}
            >
              {t('Sign out of every other browser')}
            </Button>
          ) : null}
        </div>
      </>
    )
  }

  return (
    <PageBody width="narrow">
      <div className="flex flex-col gap-3">
        {desktop ? (
          <nav
            aria-label={t('Breadcrumb')}
            className="flex items-center gap-1.5 text-sm text-muted-foreground"
          >
            <Link to={paths.security} className="text-primary underline underline-offset-[3px]">
              {t('Sign-in and security')}
            </Link>
            <ChevronRightIcon size={16} />
            <span aria-current="page">{title}</span>
          </nav>
        ) : null}
        <PageHeader
          title={title}
          description={t(
            "Browsers signed in as you. If you don't recognise one, sign it out and change your password.",
          )}
          back={{ to: paths.security, label: t('Sign-in and security') }}
        />
      </div>
      <div className="flex flex-col gap-4">{body}</div>
      <SignOutOneDialog session={signingOut} onClose={() => setSigningOut(null)} />
      <SignOutOthersDialog open={othersOpen} others={others} onOpenChange={setOthersOpen} />
    </PageBody>
  )
}
