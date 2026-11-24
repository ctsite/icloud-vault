import { useEffect, useId, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { errorMessage, fieldMessage, hasCode, isApiError } from '@/api/errors'
import { useEnableTotp, useStartTotp } from '@/api/queries'
import { CopyIcon, DownloadIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { errorClass, Field, hintClass, labelClass } from '@/components/ui/field'
import { OtpInput } from '@/components/ui/otp-input'
import { PasswordInput } from '@/components/ui/password-input'
import { QrCode } from '@/components/ui/qr-code'
import { Skeleton } from '@/components/ui/states'
import { toast } from '@/components/ui/toast'
import { UsePasskeyInstead } from '@/features/passkeys/confirm'
import { copyText, downloadText } from '@/lib/clipboard'

function groupKey(secret: string): string {
  return secret.replace(/(.{4})/g, '$1 ').trim()
}

/**
 * Turning on two-step verification: scan or type the key, confirm with a code.
 * Calls `onEnabled` with the recovery codes, which are shown only once.
 */
export function TotpEnroll({
  onEnabled,
  submitClassName,
}: {
  onEnabled: (recoveryCodes: string[]) => void
  submitClassName?: string
}) {
  const { t } = useTranslation()
  const dt = t
  const start = useStartTotp()
  const enable = useEnableTotp()
  const [code, setCode] = useState('')
  const legendId = useId()
  const errorId = useId()
  const { mutate: startMutate } = start
  const [password, setPassword] = useState('')

  useEffect(() => {
    startMutate(undefined)
  }, [startMutate])

  // The server wants the password (or a passkey) again when the sign-in is not recent.
  const passkeyRefused = isApiError(start.error) && start.error.code.startsWith('passkey.')
  const needsPassword =
    hasCode(start.error, 'auth.reauth_required', 'auth.locked') ||
    passkeyRefused ||
    (isApiError(start.error) && !!start.error.field('password'))
  const passwordError = fieldMessage(dt, start.error, 'password')
  const proofError =
    passkeyRefused || hasCode(start.error, 'auth.locked') ? errorMessage(dt, start.error) : null
  const codeError = fieldMessage(dt, enable.error, 'code')
  const otherError =
    enable.error && !codeError
      ? errorMessage(dt, enable.error)
      : start.error && !needsPassword
        ? errorMessage(dt, start.error)
        : null

  if (needsPassword) {
    return (
      <form
        noValidate
        className="flex flex-col gap-4"
        onSubmit={(event) => {
          event.preventDefault()
          if (password) start.mutate(password)
        }}
      >
        <p className="text-sm">{t('Enter your password again to continue.')}</p>
        {proofError ? (
          <Alert tone="err" role="alert">
            <p className="text-sm">{proofError}</p>
          </Alert>
        ) : null}
        <Field label={t('Password')} error={passwordError}>
          <PasswordInput
            autoComplete="current-password"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
          />
        </Field>
        <Button
          type="submit"
          variant="primary"
          className={submitClassName}
          disabled={!password || start.isPending}
        >
          {t('Continue')}
        </Button>
        <UsePasskeyInstead
          className={submitClassName ? '[&>button]:h-12 [&>button]:rounded-[10px]' : undefined}
          block={!!submitClassName}
          disabled={start.isPending}
          onProof={(proof) => start.mutate(proof)}
        />
      </form>
    )
  }

  function submit(value = code) {
    if (value.length !== 6) return
    enable.mutate(value, {
      onSuccess: (result) => {
        toast({ title: t('Two-step verification is on') })
        onEnabled(result.recoveryCodes)
      },
      onError: (error) => {
        setCode('')
        if (isApiError(error) && error.code === 'totp.setup_expired')
          start.mutate(password || undefined)
      },
    })
  }

  return (
    <div className="flex flex-col gap-5">
      {otherError ? (
        <Alert tone="err" role="alert">
          <p className="text-sm">{otherError}</p>
        </Alert>
      ) : null}
      <div className="flex flex-wrap items-start gap-5">
        {start.data ? (
          <QrCode value={start.data.otpauthUri} label={t('QR code for two-step verification')} />
        ) : (
          <Skeleton className="size-[168px] rounded-lg" />
        )}
        <div className="flex min-w-0 flex-[1_1_220px] flex-col gap-2">
          <p className="text-sm font-semibold">{t('Scan with an authenticator app')}</p>
          <p className="text-cap text-muted-foreground">
            {t(
              'Add an account in an authenticator app on your phone (Google Authenticator, 1Password, Bitwarden…) and scan this QR code.',
            )}
          </p>
          <p className="mt-1 text-cap">{t("Can't scan it? Enter this key instead:")}</p>
          <div className="flex items-stretch overflow-hidden rounded-lg border border-border bg-muted">
            <code className="min-w-0 flex-1 px-3 py-2 mono text-[13.5px] break-all">
              {start.data ? groupKey(start.data.secret) : '…'}
            </code>
            <Button
              variant="ghost"
              size="icon"
              className="h-auto rounded-none border-l border-border bg-card"
              aria-label={t('Copy')}
              disabled={!start.data}
              onClick={() => {
                if (start.data)
                  void copyText(start.data.secret).then((ok) => ok && toast({ title: t('Copied') }))
              }}
            >
              <CopyIcon size={18} />
            </Button>
          </div>
        </div>
      </div>
      <fieldset className="m-0 flex flex-col gap-2.5 border-0 p-0">
        <legend id={legendId} className={`${labelClass} mb-2.5 p-0`}>
          {t('Enter the 6 digits the app shows')}
        </legend>
        <OtpInput
          value={code}
          onChange={setCode}
          onComplete={submit}
          invalid={!!codeError}
          disabled={!start.data || enable.isPending}
          labelledBy={legendId}
          describedBy={codeError ? errorId : undefined}
          className="max-w-[360px]"
        />
        {codeError ? (
          <p id={errorId} className={errorClass}>
            {codeError}
          </p>
        ) : (
          <p className={hintClass}>{t('You can paste the whole code.')}</p>
        )}
      </fieldset>
      <Button
        variant="primary"
        className={submitClassName}
        disabled={!start.data || code.length !== 6 || enable.isPending}
        onClick={() => submit()}
      >
        {t('Turn on two-step verification')}
      </Button>
    </div>
  )
}

/** The recovery codes, shown once: copy, download, then confirm they are saved. */
export function RecoveryCodesView({
  codes,
  username,
  onDone,
  doneClassName,
}: {
  codes: readonly string[]
  username: string
  onDone: () => void
  doneClassName?: string
}) {
  const { t } = useTranslation()
  const text = `${t('Vault for iCloud recovery codes ({username})', { username })}\n\n${codes.join('\n')}\n`
  return (
    <div className="flex flex-col gap-4">
      <div className="flex flex-col gap-1.5">
        <p className="text-sm font-semibold">{t('Save your recovery codes')}</p>
        <p className="text-cap text-muted-foreground">
          {t(
            'If you lose your phone, sign in with a recovery code. Each works once, and they are shown only now, so keep them somewhere safe.',
          )}
        </p>
      </div>
      <ul
        aria-label={t('Recovery codes')}
        className="m-0 grid list-none grid-cols-2 gap-2 rounded-lg border border-border bg-muted p-3 sm:grid-cols-4"
      >
        {codes.map((code) => (
          <li key={code} className="mono text-[14px] tabular-nums">
            {code}
          </li>
        ))}
      </ul>
      <div className="flex flex-wrap gap-2">
        <Button
          size="sm"
          onClick={() =>
            void copyText(codes.join('\n')).then(
              (ok) =>
                ok &&
                toast({
                  title: t('Copied {count} recovery codes', {
                    defaultValue_one: 'Copied {count} recovery code',
                    count: codes.length,
                  }),
                }),
            )
          }
        >
          <CopyIcon size={16} />
          {t('Copy all')}
        </Button>
        <Button
          size="sm"
          onClick={() => downloadText(`icloud-vault-recovery-codes-${username}.txt`, text)}
        >
          <DownloadIcon size={16} />
          {t('Download as text')}
        </Button>
      </div>
      <Button variant="primary" className={doneClassName} onClick={onDone}>
        {t("I've saved them")}
      </Button>
    </div>
  )
}
