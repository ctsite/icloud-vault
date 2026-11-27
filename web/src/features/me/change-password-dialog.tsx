import { useTranslation } from 'react-i18next'

import { PasswordChangeFields } from './password-change-form'
import { usePasswordChangeForm } from './use-password-change-form'

import { Button } from '@/components/ui/button'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { toast } from '@/components/ui/toast'

export function ChangePasswordDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const { t } = useTranslation()
  const form = usePasswordChangeForm({
    onChanged: (passkeys) => {
      // A new password keeps the passkeys: say how many still sign in, and where to remove them.
      const reminder =
        passkeys > 0
          ? t(
              '{count} passkeys still sign in as you. Remove any you don’t recognise in Sign-in and security.',
              {
                count: passkeys,
                defaultValue_one:
                  '{count} passkey still signs in as you. If you don’t recognise it, remove it in Sign-in and security.',
              },
            )
          : null
      toast({
        title: reminder ? (
          <span className="flex flex-col gap-0.5">
            <span>{t('Password changed')}</span>
            <span className="font-normal">{reminder}</span>
          </span>
        ) : (
          t('Password changed')
        ),
      })
      onOpenChange(false)
    },
  })

  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={(value) => {
        if (!value) form.reset()
        onOpenChange(value)
      }}
      title={t('Change password')}
      footer={
        <>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {t('Cancel')}
          </Button>
          <Button variant="primary" type="submit" form="change-password" disabled={form.pending}>
            {t('Change password')}
          </Button>
        </>
      }
    >
      <form id="change-password" noValidate onSubmit={form.submit} className="flex flex-col gap-4">
        <PasswordChangeFields form={form} currentLabel={t('Current password')} />
      </form>
    </ResponsiveDialog>
  )
}
