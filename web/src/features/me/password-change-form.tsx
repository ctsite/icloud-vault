import { useTranslation } from 'react-i18next'

import type { PasswordChangeForm } from './use-password-change-form'

import { Alert } from '@/components/ui/alert'
import { Field } from '@/components/ui/field'
import { PasswordInput } from '@/components/ui/password-input'
import { PasswordMeter } from '@/features/setup/password-meter'

/** The fields of a password change: current, new with its meter, and again. */
export function PasswordChangeFields({
  form,
  currentLabel,
}: {
  form: PasswordChangeForm
  currentLabel: string
}) {
  const { t } = useTranslation()
  return (
    <>
      {form.general ? (
        <Alert tone="err" role="alert">
          <p className="text-sm">{form.general}</p>
        </Alert>
      ) : null}
      <Field label={currentLabel} error={form.errors.current}>
        <PasswordInput
          autoComplete="current-password"
          value={form.values.current}
          onChange={(event) => form.set.current(event.target.value)}
        />
      </Field>
      <Field
        label={t('New password')}
        hint={t(
          'At least 12 characters. A long sentence of unrelated words is easiest to remember and hardest to guess.',
        )}
        error={form.errors.next}
        after={<PasswordMeter password={form.values.next} />}
      >
        <PasswordInput
          autoComplete="new-password"
          value={form.values.next}
          onChange={(event) => form.set.next(event.target.value)}
        />
      </Field>
      <Field label={t('Enter the new password again')} error={form.errors.confirm}>
        <PasswordInput
          autoComplete="new-password"
          value={form.values.confirm}
          onChange={(event) => form.set.confirm(event.target.value)}
        />
      </Field>
    </>
  )
}
