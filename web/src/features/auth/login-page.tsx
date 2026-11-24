import { useId, useRef, useState, type SubmitEvent } from 'react'
import { Trans, useTranslation } from 'react-i18next'

import { AuthLayout } from './auth-layout'

import { errorMessage, isApiError } from '@/api/errors'
import { usePasskeySignIn } from '@/api/passkeys'
import { useSignIn } from '@/api/queries'
import { productName } from '@/i18n'
import { ProductMark } from '@/components/icons/product-mark'
import { usePageTitle } from '@/components/shell/page-title'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { PasswordInput } from '@/components/ui/password-input'
import { useConditionalPasskey } from '@/features/passkeys/conditional'
import { passkeyErrorText } from '@/features/passkeys/errors'
import { usePasskeyAvailability } from '@/features/passkeys/hooks'
import { PasskeyIcon } from '@/features/passkeys/icon'
import { PasskeyUnavailableNote } from '@/features/passkeys/parts'

export function Component() {
  const { t } = useTranslation()
  usePageTitle(t('Sign in'))
  const signIn = useSignIn()
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const passwordRef = useRef<HTMLInputElement>(null)
  const usernameRef = useRef<HTMLInputElement>(null)
  const [missing, setMissing] = useState<{ username: boolean; password: boolean }>({
    username: false,
    password: false,
  })
  const availability = usePasskeyAvailability()
  const passkeysHere = availability === 'available'
  const passkey = usePasskeySignIn()
  // A passkey picked from the user name field's suggestions, refused by the server.
  const [suggested, setSuggested] = useState<unknown>(null)
  const conditional = useConditionalPasskey(passkeysHere, setSuggested)
  const noteId = useId()
  const error = signIn.error
  const passkeyError = passkey.error ?? suggested
  const shown = error
    ? errorMessage(t, error)
    : passkeyError
      ? passkeyErrorText(t, passkeyError, 'sign-in')
      : null
  const credentialsWrong =
    isApiError(error) && (error.code === 'auth.invalid_credentials' || error.code === 'auth.locked')

  /** The passkey dialog: no user name needed; the autofill's request waits meanwhile. */
  function signInWithPasskey() {
    signIn.reset()
    setSuggested(null)
    void conditional
      .pause()
      .then(() => passkey.mutate(undefined, { onError: () => conditional.resume() }))
  }

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    const next = { username: !username.trim(), password: !password }
    setMissing(next)
    if (next.username) return usernameRef.current?.focus()
    if (next.password) return passwordRef.current?.focus()
    passkey.reset()
    setSuggested(null)
    signIn.mutate(
      { username: username.trim(), password },
      {
        onError: () => {
          setPassword('')
          passwordRef.current?.focus()
        },
      },
    )
  }

  return (
    <AuthLayout>
      <main
        id="main"
        className="flex w-full max-w-[400px] flex-1 flex-col justify-center gap-7 pt-14 pb-8"
      >
        <div className="flex flex-col items-center gap-3.5 text-[18px] font-semibold tracking-[-0.005em]">
          <ProductMark size={48} />
          <span>{productName}</span>
        </div>
        <form
          noValidate
          onSubmit={submit}
          className="flex flex-col gap-[18px] rounded-xl border border-border bg-card px-6 pt-7 pb-6 shadow-e1"
        >
          <h1 className="text-lg">{t('Sign in')}</h1>
          {shown ? (
            <Alert tone="err" role="alert">
              <p className="text-sm">{shown}</p>
            </Alert>
          ) : null}
          <Field
            label={t('User name')}
            error={missing.username ? t('Enter your user name.') : undefined}
          >
            <Input
              ref={usernameRef}
              size="lg"
              name="username"
              // The browser's suggestions include passkeys for this site where it can.
              autoComplete={passkeysHere ? 'username webauthn' : 'username'}
              autoCapitalize="none"
              autoCorrect="off"
              spellCheck={false}
              required
              value={username}
              onChange={(event) => {
                setUsername(event.target.value)
                if (missing.username) setMissing((m) => ({ ...m, username: false }))
              }}
            />
          </Field>
          <Field
            label={t('Password')}
            error={missing.password ? t('Enter your password.') : undefined}
          >
            <PasswordInput
              ref={passwordRef}
              size="lg"
              name="password"
              autoComplete="current-password"
              required
              value={password}
              aria-invalid={credentialsWrong || missing.password || undefined}
              onChange={(event) => {
                setPassword(event.target.value)
                if (missing.password) setMissing((m) => ({ ...m, password: false }))
              }}
            />
          </Field>
          <Button type="submit" variant="primary" size="lg" block disabled={signIn.isPending}>
            {t('Sign in')}
          </Button>
          <div className="-mt-1.5 flex flex-col gap-2">
            <Button
              size="lg"
              block
              disabled={!passkeysHere || passkey.isPending}
              aria-describedby={passkeysHere ? undefined : noteId}
              onClick={signInWithPasskey}
            >
              <PasskeyIcon />
              {t('Sign in with a passkey')}
            </Button>
            <PasskeyUnavailableNote id={noteId} availability={availability} audience="signed-out" />
          </div>
          <details className="text-sm">
            <summary className="flex min-h-8 cursor-pointer items-center text-primary">
              {t('Forgot your password?')}
            </summary>
            <p className="pt-1.5 text-muted-foreground">
              <Trans
                i18nKey="Ask an administrator of this site to reset it. Administrators who forget theirs run <cmd>icloud-vault user reset-password</cmd> on the host."
                components={{ cmd: <span className="mono" /> }}
              />
            </p>
          </details>
        </form>
      </main>
    </AuthLayout>
  )
}
