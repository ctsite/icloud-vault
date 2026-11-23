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
import { dynamicT } from '@/i18n/dynamic'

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
  const dt = dynamicT(t)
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
    if (current === 'turn-off') {
      disable.mutate(
        { password },
        {
          onSuccess: () => {
            toast({ title: t('totp.disabledToast') })
            close()
          },
        },
      )
    } else {
      renew.mutate(
        { password },
        {
          onSuccess: (result) => {
            setCodes(result.recoveryCodes)
            setPassword('')
            setView('codes')
          },
        },
      )
    }
  }

  const pending = disable.isPending || renew.isPending
  const failure = current === 'turn-off' ? disable.error : renew.error
  const passwordError = fieldMessage(dt, failure, 'password')
  const general = failure && !passwordError ? errorMessage(dt, failure) : null

  let title = t('totp.manageTitle')
  if (current === 'enroll') title = t('setup.totp.title')
  if (current === 'codes') title = t('totp.recoveryTitle')
  if (current === 'new-codes') title = t('totp.newCodes')
  if (current === 'turn-off') title = t('totp.turnOff')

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
        {t('totp.manageBody', { count: user.totp.recoveryCodesRemaining ?? 0 })}
      </p>
    )
    footer = (
      <>
        <Button variant="danger-ghost" onClick={() => setView('turn-off')}>
          {t('totp.turnOff')}
        </Button>
        <Button onClick={() => setView('new-codes')}>{t('totp.newCodes')}</Button>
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
          {current === 'turn-off' ? t('totp.turnOffBody') : t('totp.newCodesBody')}
        </p>
        {general ? (
          <Alert tone="err" role="alert">
            <p className="text-sm">{general}</p>
          </Alert>
        ) : null}
        <Field label={t('totp.passwordLabel')} error={passwordError}>
          <PasswordInput
            autoComplete="current-password"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
          />
        </Field>
      </form>
    )
    footer = (
      <>
        <Button variant="ghost" onClick={() => setView('manage')}>
          {t('common.cancel')}
        </Button>
        <Button
          variant={current === 'turn-off' ? 'danger' : 'primary'}
          type="submit"
          form="totp-confirm"
          disabled={pending || !password}
        >
          {current === 'turn-off' ? t('totp.turnOff') : t('totp.newCodes')}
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
