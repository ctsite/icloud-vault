import { useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { RecoveryCodesView, TotpEnroll } from './totp-enroll'

import { errorMessage, fieldMessage } from '@/api/errors'
import { useCurrentUser, useDisableTotp, useNewRecoveryCodes } from '@/api/queries'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Field } from '@/components/ui/field'
import { PasswordInput } from '@/components/ui/password-input'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { toast } from '@/components/ui/toast'
import { UsePasskeyInstead } from '@/features/passkeys/confirm'
import type { Confirmation } from '@/api/types'

type View = 'manage' | 'enroll' | 'codes' | 'new-codes' | 'turn-off'

/** Two-step verification: turn it on (with recovery codes), make new codes, or turn it off. */
export function TotpDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const { t } = useTranslation()
  const dt = t
  const user = useCurrentUser()
  const disable = useDisableTotp()
  const renew = useNewRecoveryCodes()
  const [view, setView] = useState<View | null>(null)
  const [codes, setCodes] = useState<string[]>([])
  const [password, setPassword] = useState('')
  const current: View = view ?? (user.totp.enabled ? 'manage' : 'enroll')

  function close() {
    onOpenChange(false)
    setView(null)
    setPassword('')
    setCodes([])
    disable.reset()
    renew.reset()
  }

  function confirmWithPassword(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    confirm({ password })
  }

  /** Turns it off or makes new codes, with the password or a passkey. */
  function confirm(proof: Confirmation) {
    if (current === 'turn-off') {
      disable.mutate(proof, {
        onSuccess: () => {
          toast({ title: t('Two-step verification is off') })
          close()
        },
      })
    } else {
      renew.mutate(proof, {
        onSuccess: (result) => {
          setCodes(result.recoveryCodes)
          setPassword('')
          setView('codes')
        },
      })
    }
  }

  const pending = disable.isPending || renew.isPending
  const failure = current === 'turn-off' ? disable.error : renew.error
  const passwordError = fieldMessage(dt, failure, 'password')
  const general = failure && !passwordError ? errorMessage(dt, failure) : null

  let title = t('Two-step verification')
  if (current === 'enroll') title = t('Set up two-step verification')
  if (current === 'codes') title = t('Save your recovery codes')
  if (current === 'new-codes') title = t('Make new recovery codes')
  if (current === 'turn-off') title = t('Turn off two-step verification')

  let body
  let footer
  if (current === 'enroll') {
    body = (
      <TotpEnroll
        onEnabled={(recoveryCodes) => {
          setCodes(recoveryCodes)
          setView('codes')
        }}
      />
    )
  } else if (current === 'codes') {
    body = <RecoveryCodesView codes={codes} username={user.username} onDone={close} />
  } else if (current === 'manage') {
    body = (
      <p className="text-sm text-muted-foreground">
        {t(
          'Signing in asks for the 6 digits from your authenticator app. {count} recovery codes left.',
          {
            defaultValue_one:
              'Signing in asks for the 6 digits from your authenticator app. {count} recovery code left.',
            count: user.totp.recoveryCodesRemaining ?? 0,
          },
        )}
      </p>
    )
    footer = (
      <>
        <Button variant="danger-ghost" onClick={() => setView('turn-off')}>
          {t('Turn off two-step verification')}
        </Button>
        <Button onClick={() => setView('new-codes')}>{t('Make new recovery codes')}</Button>
      </>
    )
  } else {
    body = (
      <form
        id="totp-confirm"
        noValidate
        onSubmit={confirmWithPassword}
        className="flex flex-col gap-4"
      >
        <p className="text-sm text-muted-foreground">
          {current === 'turn-off'
            ? t("Signing in will need only your password. Enter your password to confirm it's you.")
            : t("All old recovery codes stop working. Enter your password to confirm it's you.")}
        </p>
        {general ? (
          <Alert tone="err" role="alert">
            <p className="text-sm">{general}</p>
          </Alert>
        ) : null}
        <Field label={t('Current password')} error={passwordError}>
          <PasswordInput
            autoComplete="current-password"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
          />
        </Field>
        <UsePasskeyInstead disabled={pending} onProof={confirm} />
      </form>
    )
    footer = (
      <>
        <Button variant="ghost" onClick={() => setView('manage')}>
          {t('Cancel')}
        </Button>
        <Button
          variant={current === 'turn-off' ? 'danger' : 'primary'}
          type="submit"
          form="totp-confirm"
          disabled={pending || !password}
        >
          {current === 'turn-off'
            ? t('Turn off two-step verification')
            : t('Make new recovery codes')}
        </Button>
      </>
    )
  }

  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={(value) => {
        if (!value) close()
        else onOpenChange(true)
      }}
      title={title}
      footer={footer}
      className="md:max-w-[560px]"
    >
      {body}
    </ResponsiveDialog>
  )
}
