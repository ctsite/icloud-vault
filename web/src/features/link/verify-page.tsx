import { useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useLocation, useNavigate, useParams } from 'react-router'

import { useCodeStep } from './code-step'
import { FlowFrame } from './flow-frame'
import { useStepFocus } from './use-step-focus'
import { KeepPasswordSwitch } from './sign-in-step'

import { useAccountDetail, useSyncControl } from '@/api/accounts'
import { errorMessage, fieldMessage, hasCode, isApiError, serverText } from '@/api/errors'
import { cancelAppleSession, useSignInAgain } from '@/api/link'
import { useCurrentUser } from '@/api/queries'
import type { AccountDetail, AppleSession } from '@/api/types'
import { AlertCircleIcon, CheckCircleIcon, IdCardIcon, LockIcon } from '@/components/icons/icons'
import { usePageTitle } from '@/components/shell/page-title'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Field } from '@/components/ui/field'
import { PasswordInput } from '@/components/ui/password-input'
import { EmptyState, ErrorState } from '@/components/ui/states'
import { StatusPill } from '@/components/ui/status'
import { formatDate, formatDateTime } from '@/lib/format'

const formId = 'sign-in-again'

/** The account's own page: in administration for administrators, under Me for its owner. */
function accountPath(admin: boolean, id: string): string {
  return admin
    ? `/admin/accounts/${encodeURIComponent(id)}`
    : `/me/accounts/${encodeURIComponent(id)}`
}

function useLeave(fallback: string) {
  const navigate = useNavigate()
  const location = useLocation()
  return () => {
    if (location.key !== 'default') void navigate(-1)
    else void navigate(fallback, { replace: true })
  }
}

function AccountCard({ account }: { account: AccountDetail }) {
  return (
    <div className="flex items-center gap-3 rounded-xl border border-border bg-card px-4 py-3.5">
      <span className="grid size-10 place-items-center rounded-[10px] bg-muted text-muted-foreground">
        <IdCardIcon />
      </span>
      <div className="flex min-w-0 flex-1 flex-col">
        <p className="font-semibold">{account.name}</p>
        <p className="truncate text-cap text-muted-foreground">{account.appleId}</p>
      </div>
      <StatusPill status={account.status} />
    </div>
  )
}

/** The code from the trusted device, in the page's frame. */
function CodePhase({
  session,
  step,
  onSession,
  onVerified,
  onBack,
  onRestart,
  onCancel,
}: {
  session: AppleSession
  step: number
  onSession: (session: AppleSession) => void
  onVerified: (session: AppleSession) => void
  onBack: () => void
  onRestart: () => void
  onCancel: () => void
}) {
  const { t } = useTranslation()
  const code = useCodeStep({
    session,
    onSession,
    onVerified,
    onRestart,
    restartLabel: t('Start over'),
    refusedLabel: t('Start over'),
    formId,
  })
  return (
    <FlowFrame
      title={t('Sign in again')}
      step={step}
      total={step}
      onBack={onBack}
      onCancel={onCancel}
      primary={code.primary}
      footerLine={false}
    >
      {code.content}
    </FlowFrame>
  )
}

function SignInAgain({ account }: { account: AccountDetail }) {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const user = useCurrentUser()
  const admin = user.role === 'admin' || user.role === 'super_admin'
  const signIn = useSignInAgain(account.id)
  const sync = useSyncControl(account.id)
  const [phase, setPhase] = useState<'start' | 'code' | 'done'>('start')
  const [session, setSession] = useState<AppleSession | null>(null)
  // Apple refused the stored password: ask for the current one.
  const [storedRejected, setStoredRejected] = useState(false)
  const [password, setPassword] = useState('')
  const [keepPassword, setKeepPassword] = useState(account.signIn.passwordStored)
  const [missing, setMissing] = useState<string | null>(null)
  const needsPassword = !account.signIn.passwordStored || storedRejected
  const total = needsPassword ? 2 : 1
  const leave = useLeave(accountPath(admin, account.id))
  useStepFocus(`${phase}-${needsPassword ? 'password' : 'stored'}`)

  const cancel = () => {
    if (session && phase === 'code') cancelAppleSession(session.id)
    leave()
  }

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    if (needsPassword && !password) {
      setMissing(t("Enter the Apple ID's password."))
      document.getElementById('again-password')?.focus()
      return
    }
    setMissing(null)
    signIn.mutate(needsPassword ? { password, keepPassword } : {}, {
      onSuccess: (next) => {
        setSession(next)
        setPassword('')
        setPhase(next.state === 'verified' ? 'done' : 'code')
      },
      onError: (error) => {
        if (hasCode(error, 'validation.failed') && isApiError(error)) {
          const field = error.field('password')
          if (
            field?.code === 'apple.stored_password_wrong' ||
            field?.code === 'apple.password_required'
          ) {
            setStoredRejected(true)
            setKeepPassword(true)
          }
          requestAnimationFrame(() => document.getElementById('again-password')?.focus())
        }
      },
    })
  }

  if (phase === 'done') {
    const trustUntil = account.signIn.trustExpiresAt
    const disabled = account.status === 'disabled'
    return (
      <FlowFrame
        title={t('Sign in again')}
        onCancel={leave}
        primary={
          disabled || account.sync ? (
            <Button variant="primary" size="lg" block className="md:w-auto" asChild>
              <Link to={accountPath(admin, account.id)}>{t('Go to the account')}</Link>
            </Button>
          ) : (
            <Button
              variant="primary"
              size="lg"
              block
              className="md:w-auto"
              disabled={sync.isPending}
              onClick={() =>
                sync.mutate('start', {
                  onSuccess: () => void navigate(accountPath(admin, account.id), { replace: true }),
                })
              }
            >
              {t('Sync now')}
            </Button>
          )
        }
        secondary={
          disabled || account.sync ? undefined : (
            <Button variant="ghost" size="lg" block className="text-primary md:w-auto" asChild>
              <Link to={accountPath(admin, account.id)}>{t('Go to the account')}</Link>
            </Button>
          )
        }
      >
        <div className="flex flex-col gap-2.5">
          <span className="grid size-14 place-items-center rounded-2xl bg-st-ok-bg text-st-ok">
            <CheckCircleIcon size={28} />
          </span>
          <h1 className="text-xl">
            {t('{account} is signed in again', { account: account.name })}
          </h1>
          {trustUntil ? (
            <p className="text-body text-muted-foreground">
              {t('Apple trusts this sign-in until {date}.', { date: formatDate(trustUntil) })}
            </p>
          ) : null}
          <p className="text-body text-muted-foreground">
            {disabled
              ? t("This account is turned off, so it won't sync until it's turned on.")
              : account.nextRunAt
                ? t('Syncing resumes on schedule; the next sync starts on {when}.', {
                    when: formatDateTime(account.nextRunAt),
                  })
                : t('Syncing resumes on schedule.')}
          </p>
        </div>
        {sync.error ? (
          <Alert tone="err" role="alert">
            <p>{errorMessage(t, sync.error)}</p>
          </Alert>
        ) : null}
      </FlowFrame>
    )
  }

  if (phase === 'code' && session) {
    return (
      <CodePhase
        session={session}
        step={total}
        onSession={setSession}
        onVerified={(next) => {
          setSession(next)
          setPhase('done')
        }}
        onBack={() => {
          cancelAppleSession(session.id)
          setSession(null)
          signIn.reset()
          setPhase('start')
        }}
        onRestart={() => {
          setSession(null)
          signIn.reset()
          setPhase('start')
        }}
        onCancel={cancel}
      />
    )
  }

  const reason = account.statusDetail
    ? serverText(t, account.statusDetail.message, account.statusDetail.args)
    : account.status === 'needs_reauth'
      ? t("Apple's sign-in expired and syncing is paused.")
      : account.signIn.trustExpiresAt
        ? t(
            'Apple trusts the current sign-in until {date}. Signing in again now starts a new period.',
            {
              date: formatDate(account.signIn.trustExpiresAt),
            },
          )
        : null
  const passwordError = missing ?? fieldMessage(t, signIn.error, 'password')
  const otherError =
    signIn.error && !fieldMessage(t, signIn.error, 'password')
      ? errorMessage(t, signIn.error)
      : null
  const ownerIsOther = account.owner.id !== user.id

  return (
    <FlowFrame
      title={t('Sign in again')}
      step={1}
      total={total}
      onCancel={cancel}
      primary={
        <Button
          type="submit"
          form={formId}
          variant="primary"
          size="lg"
          block
          className="md:w-auto"
          disabled={signIn.isPending}
        >
          {needsPassword ? t('Sign in') : t('Send the code')}
        </Button>
      }
    >
      <form id={formId} noValidate onSubmit={submit} className="flex flex-col gap-5">
        <div className="flex flex-col gap-2">
          <h1 className="text-xl">
            {account.status === 'needs_reauth'
              ? t('Sign in to Apple again')
              : t('Renew the sign-in to Apple')}
          </h1>
          {reason ? <p className="text-body text-muted-foreground">{reason}</p> : null}
        </div>
        <AccountCard account={account} />
        {otherError ? (
          <Alert tone="err" role="alert" icon={<AlertCircleIcon />}>
            <p>{otherError}</p>
          </Alert>
        ) : null}
        {needsPassword ? (
          <>
            <Field
              id="again-password"
              label={t('Apple ID password')}
              hint={
                storedRejected
                  ? undefined
                  : t("This account's password isn't stored, so Apple needs it again.")
              }
              error={passwordError}
            >
              <PasswordInput
                size="lg"
                autoComplete="off"
                value={password}
                onChange={(e) => {
                  setMissing(null)
                  setPassword(e.target.value)
                }}
              />
            </Field>
            <KeepPasswordSwitch checked={keepPassword} onCheckedChange={setKeepPassword} />
          </>
        ) : null}
        {account.statusDetail ? null : (
          <p className="text-sm text-muted-foreground">
            {ownerIsOther
              ? t(
                  "The code goes to the trusted devices of {appleId}: have {owner}'s iPhone, iPad or Mac nearby.",
                  { appleId: account.appleId, owner: account.owner.displayName },
                )
              : t('The code goes to the trusted devices of {appleId}.', {
                  appleId: account.appleId,
                })}
          </p>
        )}
      </form>
    </FlowFrame>
  )
}

/**
 * Signing an iCloud account in to Apple again (a full page without the
 * navigation): only the code when the password is stored, the password and
 * the code when it is not. For the owner and administrators.
 */
export function Component() {
  const { t } = useTranslation()
  const { id = '' } = useParams()
  const detail = useAccountDetail(id)
  const leave = useLeave('/')
  usePageTitle(t('Sign in again'))

  if (detail.isPending) {
    return (
      <main id="main" className="grid min-h-dvh place-items-center" aria-busy="true">
        <span className="sr-only">{t('Loading…')}</span>
      </main>
    )
  }
  if (detail.isError) {
    const missing = isApiError(detail.error) && detail.error.status === 404
    return (
      <main id="main" className="mx-auto flex w-full max-w-[560px] flex-col px-4 pt-10 md:pt-16">
        {missing ? (
          <EmptyState
            as="h1"
            icon={<IdCardIcon />}
            title={t("This iCloud account wasn't found")}
            className="py-10"
            action={
              <Button size="sm" asChild>
                <Link to="/">{t('Back to Photos')}</Link>
              </Button>
            }
          >
            {t("It may have been removed, or it isn't shared with you.")}
          </EmptyState>
        ) : (
          <ErrorState
            as="h1"
            title={t("Can't load this iCloud account")}
            details={errorMessage(t, detail.error)}
            action={
              <Button size="sm" onClick={() => void detail.refetch()}>
                {t('Try again')}
              </Button>
            }
          >
            {t(
              'The service may be restarting, or the network dropped for a moment. Try again shortly.',
            )}
          </ErrorState>
        )}
      </main>
    )
  }
  const account = detail.data
  if (!account.canManage) {
    return (
      <main id="main" className="mx-auto flex w-full max-w-[560px] flex-col px-4 pt-10 md:pt-16">
        <EmptyState
          as="h1"
          icon={<LockIcon />}
          title={t('Only the owner or an administrator can sign this account in again')}
          className="py-10"
          action={
            <Button size="sm" onClick={leave}>
              {t('Back')}
            </Button>
          }
        >
          {t(
            "Ask {owner} or an administrator to do it. The code goes to {owner}'s trusted devices.",
            {
              owner: account.owner.displayName,
            },
          )}
        </EmptyState>
      </main>
    )
  }
  return <SignInAgain account={account} />
}
