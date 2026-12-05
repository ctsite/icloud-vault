import { useId, useState, type SubmitEvent, type ReactNode } from 'react'
import { Trans, useTranslation } from 'react-i18next'

import { useNow } from './use-now'

import {
  errorMessage,
  fieldMessage,
  hasCode,
  isApiError,
  serverText,
  type ApiError,
} from '@/api/errors'
import { linkApi, useResendCode, useVerifyCode } from '@/api/link'
import { linkMessages, type AppleSession } from '@/api/types'
import { AlertCircleIcon, PhoneIcon, RetryIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { errorClass, hintClass, labelClass } from '@/components/ui/field'
import { OtpInput } from '@/components/ui/otp-input'

/** Apple refused the Apple ID itself: another one, or a change on Apple's side, is needed. */
const refusalCodes = [
  'apple.adp',
  'apple.web_access_off',
  'apple.wrong_region',
  'apple.repair_needed',
  'apple.sms_only',
  'apple.security_key',
]

/** Errors after which the session is gone: the person starts the sign-in again. */
const endingCodes = [
  ...refusalCodes,
  'link.session_expired',
  'apple.too_many_codes',
  'apple.unavailable',
  'apple.account_locked',
  'link.paused',
]

export interface CodeStep {
  content: ReactNode
  primary: ReactNode
}

/**
 * The code step of linking and of signing in again: Apple's code from a
 * trusted device, six boxes that take a pasted code, a new code after a short
 * wait, and what to do when the session ran out or Apple refused the account.
 */
export function useCodeStep({
  session,
  onSession,
  onVerified,
  onRestart,
  restartLabel,
  refusedLabel,
  formId,
}: {
  session: AppleSession
  onSession: (session: AppleSession) => void
  onVerified: (session: AppleSession) => void
  /** Back to signing in (the session is gone). */
  onRestart: () => void
  /** The way back after the session ran out or too many wrong codes. */
  restartLabel: string
  /** The way back after Apple refused the account (Advanced Data Protection…). */
  refusedLabel: string
  formId: string
}): CodeStep {
  const { t } = useTranslation()
  const ids = useId()
  const legendId = `${ids}-legend`
  const hintId = `${ids}-hint`
  const errorId = `${ids}-error`
  const verify = useVerifyCode()
  const resend = useResendCode()
  const [code, setCode] = useState('')
  const [fieldError, setFieldError] = useState<string | null>(null)
  const [problem, setProblem] = useState<string | null>(null)
  const [ended, setEnded] = useState<ApiError | null>(null)
  const [resent, setResent] = useState(false)
  const [boxesKey, setBoxesKey] = useState(0)
  const now = useNow(!ended)
  const length = session.codeLength
  const timedOut = !ended && now >= Date.parse(session.expiresAt)
  const resendIn = session.resendAt
    ? Math.max(0, Math.ceil((Date.parse(session.resendAt) - now) / 1000))
    : 0

  /**
   * Reads the session again: how many tries are left after a wrong code, or
   * where it is after an answer that did not fit (`link.wrong_step`). If it
   * is gone, the sign-in ended with `why`.
   */
  function reload(why: ApiError | null) {
    linkApi.session(session.id).then(
      (next) => {
        if (next.state === 'verified') onVerified(next)
        else onSession(next)
      },
      (error: unknown) => {
        if (hasCode(error, 'link.session_expired')) setEnded(why ?? (error as ApiError))
      },
    )
  }

  function failed(error: unknown) {
    if (isApiError(error) && endingCodes.includes(error.code)) {
      setEnded(error)
      return
    }
    const field = fieldMessage(t, error, 'code')
    if (field) {
      setFieldError(field)
      setProblem(null)
      reload(null)
      return
    }
    setProblem(errorMessage(t, error))
    // Anything else may have ended the sign-in on the server (Apple asked to
    // slow down while sending a code), or found it further along.
    if (isApiError(error) && error.code !== 'apple.code_too_soon') reload(error)
  }

  function submit(value: string) {
    if (verify.isPending || ended || timedOut) return
    setResent(false)
    if (value.length < length) {
      setFieldError(t('Enter all {n} digits.', { n: length }))
      return
    }
    setFieldError(null)
    setProblem(null)
    verify.mutate(
      { id: session.id, code: value },
      {
        onSuccess: (next) => onVerified(next),
        onError: failed,
      },
    )
  }

  function onSubmit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    submit(code)
  }

  function sendAgain() {
    setFieldError(null)
    setProblem(null)
    resend.mutate(session.id, {
      onSuccess: (next) => {
        onSession(next)
        // Apple forgets the code before: clear the boxes for the new one.
        setCode('')
        setBoxesKey((k) => k + 1)
        setResent(true)
      },
      onError: (error) => {
        if (hasCode(error, 'apple.code_too_soon', 'link.resend_limit')) {
          setProblem(errorMessage(t, error))
          if (hasCode(error, 'link.resend_limit')) onSession({ ...session, resendsLeft: 0 })
        } else failed(error)
      },
    })
  }

  if (ended || timedOut) {
    const message = ended
      ? errorMessage(t, ended)
      : t("Apple's sign-in for this account timed out. Sign in again to continue.")
    const refused = ended !== null && hasCode(ended, ...refusalCodes)
    return {
      content: (
        <form id={formId} className="flex flex-col gap-5" onSubmit={(e) => e.preventDefault()}>
          <h1 className="text-xl">
            {refused ? t("This Apple ID can't be backed up yet") : t('Sign in to Apple again')}
          </h1>
          <Alert tone={refused ? 'err' : 'warn'} role="alert" icon={<AlertCircleIcon />}>
            <p>{message}</p>
          </Alert>
        </form>
      ),
      primary: (
        <Button variant="primary" size="lg" block className="md:w-auto" onClick={onRestart}>
          {refused ? refusedLabel : restartLabel}
        </Button>
      ),
    }
  }

  // Shown once a code was wrong (the server counts them; five end the sign-in).
  const triesShown = session.attemptsLeft > 0 && session.attemptsLeft < 5
  const noMoreCodes = session.resendsLeft === 0
  const describedBy = [fieldError ? errorId : null, fieldError ? null : hintId]
    .filter(Boolean)
    .join(' ')

  return {
    content: (
      <form id={formId} noValidate className="flex flex-col max-md:pt-1" onSubmit={onSubmit}>
        <div className="flex flex-col gap-2.5">
          <span className="grid size-14 place-items-center rounded-2xl bg-primary-soft text-primary-soft-foreground">
            <PhoneIcon size={28} />
          </span>
          <h1 className="text-xl">{t('Enter the code')}</h1>
          <p className="text-body text-muted-foreground">
            <Trans
              i18nKey="The code was sent to the trusted devices of <strong>{appleId}</strong>. Tap Allow on a device, then enter the {n} digits it shows."
              values={{ appleId: session.appleId, n: length }}
              components={{
                strong: <span className="font-semibold wrap-anywhere text-foreground" />,
              }}
            />
          </p>
        </div>
        {problem ? (
          <Alert tone="err" role="alert" className="mt-6">
            <p>{problem}</p>
          </Alert>
        ) : null}
        <fieldset className="m-0 mt-7 flex min-w-0 flex-col gap-2.5 border-0 p-0">
          <legend id={legendId} className={`${labelClass} mb-2.5 p-0`}>
            {t('Code')}
          </legend>
          <OtpInput
            key={boxesKey}
            value={code}
            length={length}
            onChange={(value) => {
              setCode(value)
              if (fieldError) setFieldError(null)
            }}
            onComplete={submit}
            invalid={!!fieldError}
            focusOnMount
            labelledBy={legendId}
            describedBy={describedBy}
            className="md:max-w-[380px]"
          />
          {fieldError ? (
            <p id={errorId} role="alert" className={errorClass}>
              <AlertCircleIcon size={16} className="mt-0.5" />
              <span>{fieldError}</span>
            </p>
          ) : (
            <p id={hintId} className={hintClass}>
              {t('You can paste the whole code.')}
            </p>
          )}
          {triesShown ? (
            <p className="text-cap text-muted-foreground tabular-nums">
              {t('{count} more wrong codes end this sign-in.', {
                count: session.attemptsLeft,
                defaultValue_one: 'One more wrong code ends this sign-in.',
              })}
            </p>
          ) : null}
        </fieldset>
        <div className="mt-6 flex flex-col items-start gap-0.5">
          <p className="text-sm text-muted-foreground">{t("Didn't get it?")}</p>
          <Button
            variant="ghost"
            className="-ml-2 h-11 px-2 text-primary"
            disabled={resendIn > 0 || resend.isPending || noMoreCodes}
            onClick={sendAgain}
          >
            <RetryIcon />
            {t('Send a new code')}
          </Button>
          {noMoreCodes ? (
            <p className="text-cap text-muted-foreground">
              {serverText(t, linkMessages.resendLimit)}
            </p>
          ) : resendIn > 0 ? (
            <p className="text-cap text-muted-foreground tabular-nums">
              {t('You can ask for a new code in {count} seconds.', {
                count: resendIn,
                defaultValue_one: 'You can ask for a new code in {count} second.',
              })}
            </p>
          ) : null}
          <p role="status" className="text-cap text-muted-foreground">
            {resent ? t('A new code was sent. The code before it no longer works.') : ''}
          </p>
        </div>
      </form>
    ),
    primary: (
      <Button
        type="submit"
        form={formId}
        variant="primary"
        size="lg"
        block
        className="md:w-auto"
        disabled={code.length < length || verify.isPending}
      >
        {t('Verify')}
      </Button>
    ),
  }
}
