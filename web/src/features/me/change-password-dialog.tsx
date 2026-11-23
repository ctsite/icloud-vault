import { useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { errorMessage, fieldMessage, isApiError } from '@/api/errors'
import { useChangePassword } from '@/api/queries'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Field } from '@/components/ui/field'
import { PasswordInput } from '@/components/ui/password-input'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { toast } from '@/components/ui/toast'
import { PasswordMeter } from '@/features/setup/password-meter'
import { dynamicT } from '@/i18n/dynamic'
import { minPasswordLength } from '@/lib/password'

export function ChangePasswordDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const { t } = useTranslation()
  const dt = dynamicT(t)
  const change = useChangePassword()
  const [current, setCurrent] = useState('')
  const [next, setNext] = useState('')
  const [confirm, setConfirm] = useState('')
  const [tried, setTried] = useState(false)

  function reset() {
    setCurrent('')
    setNext('')
    setConfirm('')
    setTried(false)
    change.reset()
  }

  const tooShort = Array.from(next).length < minPasswordLength
  const mismatch = confirm !== next
  const errors = {
    current:
      (tried && !current ? t('errors.auth.password_incorrect') : undefined) ??
      fieldMessage(dt, change.error, 'currentPassword'),
    next:
      (tried && tooShort
        ? t('errors.password.too_short', { min: minPasswordLength })
        : undefined) ?? fieldMessage(dt, change.error, 'newPassword', { min: minPasswordLength }),
    confirm: tried && mismatch ? t('setup.admin.mismatch') : undefined,
  }
  const general =
    change.error && !(isApiError(change.error) && Object.keys(change.error.fields).length > 0)
      ? errorMessage(dt, change.error)
      : null

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    setTried(true)
    if (!current || tooShort || mismatch) return
    change.mutate(
      { currentPassword: current, newPassword: next },
      {
        onSuccess: () => {
          toast({ title: t('me.changePassword.done') })
          reset()
          onOpenChange(false)
        },
      },
    )
  }

  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={(value) => {
        if (!value) reset()
        onOpenChange(value)
      }}
      title={t('me.changePassword.title')}
      footer={
        <>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {t('common.cancel')}
          </Button>
          <Button
            variant="primary"
            type="submit"
            form="change-password"
            disabled={change.isPending}
          >
            {t('me.changePassword.submit')}
          </Button>
        </>
      }
    >
      <form id="change-password" noValidate onSubmit={submit} className="flex flex-col gap-4">
        {general ? (
          <Alert tone="err" role="alert">
            <p className="text-sm">{general}</p>
          </Alert>
        ) : null}
        <Field label={t('me.changePassword.current')} error={errors.current}>
          <PasswordInput
            autoComplete="current-password"
            value={current}
            onChange={(event) => setCurrent(event.target.value)}
          />
        </Field>
        <Field
          label={t('me.changePassword.new')}
          hint={t('password.hint')}
          error={errors.next}
          after={<PasswordMeter password={next} />}
        >
          <PasswordInput
            autoComplete="new-password"
            value={next}
            onChange={(event) => setNext(event.target.value)}
          />
        </Field>
        <Field label={t('me.changePassword.confirm')} error={errors.confirm}>
          <PasswordInput
            autoComplete="new-password"
            value={confirm}
            onChange={(event) => setConfirm(event.target.value)}
          />
        </Field>
      </form>
    </ResponsiveDialog>
  )
}
