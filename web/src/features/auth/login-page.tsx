import { useRef, useState, type SubmitEvent } from 'react'
import { Trans, useTranslation } from 'react-i18next'

import { AuthLayout } from './auth-layout'

import { errorMessage, isApiError } from '@/api/errors'
import { useSignIn } from '@/api/queries'
import { ProductMark } from '@/components/icons/product-mark'
import { usePageTitle } from '@/components/shell/page-title'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { PasswordInput } from '@/components/ui/password-input'
import { dynamicT } from '@/i18n/dynamic'

export function Component() {
  const { t } = useTranslation()
  usePageTitle(t('auth.signIn.title'))
  const signIn = useSignIn()
  const [username, setUsername] = useState('')
  const [password, setPassword] = useState('')
  const passwordRef = useRef<HTMLInputElement>(null)
  const usernameRef = useRef<HTMLInputElement>(null)
  const [missing, setMissing] = useState<{ username: boolean; password: boolean }>({
    username: false,
    password: false,
  })
  const error = signIn.error
  const credentialsWrong =
    isApiError(error) && (error.code === 'auth.invalid_credentials' || error.code === 'auth.locked')

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    const next = { username: !username.trim(), password: !password }
    setMissing(next)
    if (next.username) return usernameRef.current?.focus()
    if (next.password) return passwordRef.current?.focus()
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
          <span>{t('app.name')}</span>
        </div>
        <form
          noValidate
          onSubmit={submit}
          className="flex flex-col gap-[18px] rounded-xl border border-border bg-card px-6 pt-7 pb-6 shadow-e1"
        >
          <h1 className="text-lg">{t('auth.signIn.title')}</h1>
          {error ? (
            <Alert tone="err" role="alert">
              <p className="text-sm">{errorMessage(dynamicT(t), error)}</p>
            </Alert>
          ) : null}
          <Field
            label={t('auth.signIn.username')}
            error={missing.username ? t('auth.signIn.usernameRequired') : undefined}
          >
            <Input
              ref={usernameRef}
              size="lg"
              name="username"
              autoComplete="username"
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
            label={t('auth.signIn.password')}
            error={missing.password ? t('auth.signIn.passwordRequired') : undefined}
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
            {t('auth.signIn.submit')}
          </Button>
          <details className="text-sm">
            <summary className="flex min-h-8 cursor-pointer items-center text-primary">
              {t('auth.signIn.forgot')}
            </summary>
            <p className="pt-1.5 text-muted-foreground">
              <Trans
                i18nKey="auth.signIn.forgotBody"
                components={{ cmd: <span className="mono" /> }}
              />
            </p>
          </details>
        </form>
      </main>
    </AuthLayout>
  )
}
