import { useEffect, useId, useRef, useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { PublicFooter } from './auth-layout'

import { errorMessage, isApiError } from '@/api/errors'
import { useSession, useSignOut, useVerifyTotp } from '@/api/queries'
import { ChevronLeftIcon, ShieldCheckIcon } from '@/components/icons/icons'
import { usePageTitle } from '@/components/shell/page-title'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Field, hintClass, labelClass } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { OtpInput } from '@/components/ui/otp-input'

/** Second step of signing in: the authenticator code, or a recovery code. */
export function Component() {
  const { t } = useTranslation()
  usePageTitle(t('Two-step verification'))
  const session = useSession().data
  const verify = useVerifyTotp()
  const signOut = useSignOut()
  const [mode, setMode] = useState<'code' | 'recovery'>('code')
  const [code, setCode] = useState('')
  const [recovery, setRecovery] = useState('')
  const recoveryRef = useRef<HTMLInputElement>(null)
  const legendId = useId()
  const hintId = useId()
  const wrong =
    isApiError(verify.error) &&
    (verify.error.code === 'auth.totp_invalid' ||
      verify.error.code === 'auth.recovery_code_invalid')

  function send(value?: string) {
    if (mode === 'code') {
      const digits = value ?? code
      if (digits.length !== 6) return
      verify.mutate({ code: digits }, { onError: () => setCode('') })
    } else if (recovery.trim()) {
      verify.mutate({ recoveryCode: recovery.trim() })
    }
  }

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    send()
  }

  useEffect(() => {
    // The recovery field replaces the code boxes the person just switched away from.
    if (mode === 'recovery') recoveryRef.current?.focus()
  }, [mode])

  function switchMode() {
    verify.reset()
    setMode((m) => (m === 'code' ? 'recovery' : 'code'))
  }

  return (
    <div className="flex min-h-dvh flex-col">
      <header className="flex items-center px-1 py-1.5">
        <Button
          variant="ghost"
          className="h-11 gap-0.5 pr-3 pl-1.5"
          onClick={() => signOut.mutate()}
        >
          <ChevronLeftIcon size={24} />
          {t('Use another account')}
        </Button>
      </header>
      <main
        id="main"
        className="mx-auto flex w-full max-w-[400px] flex-1 flex-col px-5 pt-7 md:justify-center md:px-0 md:pt-0 md:pb-14"
      >
        <form
          noValidate
          onSubmit={submit}
          className="flex flex-1 flex-col md:flex-none md:rounded-xl md:border md:border-border md:bg-card md:px-6 md:pt-7 md:pb-6 md:shadow-e1"
        >
          <div className="flex flex-col gap-2.5">
            <span className="grid size-14 place-items-center rounded-2xl bg-primary-soft text-primary-soft-foreground">
              <ShieldCheckIcon size={28} />
            </span>
            <h1 className="text-xl">{t('Two-step verification')}</h1>
            <p className="text-body text-muted-foreground">
              {t(
                'Open your authenticator app and enter the 6 digits it shows for “Vault for iCloud ({username})”.',
                { username: session?.pendingUsername ?? '' },
              )}
            </p>
          </div>
          {verify.error ? (
            <Alert tone="err" role="alert" className="mt-5">
              <p className="text-sm">{errorMessage(t, verify.error)}</p>
            </Alert>
          ) : null}
          {mode === 'code' ? (
            <fieldset className="m-0 mt-7 flex flex-col gap-2.5 border-0 p-0">
              <legend id={legendId} className={`${labelClass} mb-2.5 p-0`}>
                {t('Verification code')}
              </legend>
              <OtpInput
                value={code}
                onChange={setCode}
                onComplete={(value) => send(value)}
                invalid={wrong}
                disabled={verify.isPending}
                focusOnMount
                labelledBy={legendId}
                describedBy={hintId}
              />
              <p id={hintId} className={hintClass}>
                {t('You can paste the whole code.')}
              </p>
            </fieldset>
          ) : (
            <Field
              className="mt-7"
              label={t('Recovery code')}
              hint={t('Each recovery code works once.')}
            >
              <Input
                size="lg"
                className="mono tracking-[0.06em] uppercase"
                autoComplete="off"
                autoCapitalize="characters"
                spellCheck={false}
                value={recovery}
                aria-invalid={wrong || undefined}
                ref={recoveryRef}
                onChange={(event) => setRecovery(event.target.value)}
              />
            </Field>
          )}
          <div className="mt-5">
            <Button variant="ghost" className="-ml-2 h-11 px-2 text-primary" onClick={switchMode}>
              {mode === 'code' ? t('Use a recovery code') : t('Use the app instead')}
            </Button>
          </div>
          <div className="mt-auto pt-3 pb-[30px] md:mt-5 md:pt-0 md:pb-0">
            <Button type="submit" variant="primary" size="lg" block disabled={verify.isPending}>
              {t('Verify')}
            </Button>
          </div>
        </form>
      </main>
      <div className="hidden justify-center md:flex">
        <PublicFooter withLanguage={false} />
      </div>
    </div>
  )
}
