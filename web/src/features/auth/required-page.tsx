import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Navigate, useSearchParams } from 'react-router'

import { PublicFooter } from './auth-layout'

import { useCurrentUser, useSession, useSignOut } from '@/api/queries'
import { safeNext } from '@/app/next'
import { ProductMark } from '@/components/icons/product-mark'
import { usePageTitle } from '@/components/shell/page-title'
import { Button } from '@/components/ui/button'
import { toast } from '@/components/ui/toast'
import { PasswordChangeFields } from '@/features/me/password-change-form'
import { passkeysKept, usePasswordChangeForm } from '@/features/me/use-password-change-form'
import { RecoveryCodesView, TotpEnroll } from '@/features/me/totp-enroll'

/**
 * What a signed-in user must do before anything else (the session's
 * `restriction`): choose a new password after an administrator set one, or
 * set up two-step verification when the site requires it. Every other page
 * leads here until it is done; signing out is always possible.
 */
export function Component() {
  const { t } = useTranslation()
  const session = useSession().data
  const user = useCurrentUser()
  const signOut = useSignOut()
  const [params] = useSearchParams()
  const next = safeNext(params.get('next'))
  const [codes, setCodes] = useState<string[] | null>(null)
  const restriction = session?.restriction ?? null
  const passwordForm = usePasswordChangeForm({
    // A new password keeps the passkeys: say how many still sign in, and where to remove them.
    onChanged: (passkeys) => {
      const reminder = passkeysKept(t, passkeys)
      if (reminder) toast({ title: reminder })
    },
  })

  const title =
    restriction === 'auth.password_change_required'
      ? t('Choose a new password')
      : t('Set up two-step verification')
  usePageTitle(title)

  // Done (and, after two-step verification, the recovery codes seen): on to the page asked for.
  if (!restriction && !codes) return <Navigate to={next} replace />

  return (
    <div className="flex min-h-dvh flex-col items-center px-4">
      <main id="main" className="flex w-full max-w-[480px] flex-col gap-7 pt-10 pb-12 md:pt-14">
        <div className="flex flex-col gap-4">
          <ProductMark size={40} />
          <h1 className="text-display">{codes ? t('Save your recovery codes') : title}</h1>
          {codes ? null : (
            <p className="text-body text-muted-foreground">
              {restriction === 'auth.password_change_required'
                ? t(
                    'An administrator set a temporary password for {name}. Choose your own before you continue; nobody else will know it.',
                    { name: user.displayName },
                  )
                : t(
                    'This site asks everyone to use two-step verification. Set it up with an authenticator app before you continue.',
                  )}
            </p>
          )}
        </div>
        <div className="flex flex-col gap-5 rounded-xl border border-border bg-card p-6">
          {codes ? (
            <RecoveryCodesView
              codes={codes}
              username={user.username}
              onDone={() => setCodes(null)}
              doneClassName="h-12 w-full rounded-[10px] text-[16px]"
            />
          ) : restriction === 'auth.password_change_required' ? (
            <form noValidate onSubmit={passwordForm.submit} className="flex flex-col gap-4">
              <PasswordChangeFields form={passwordForm} currentLabel={t('Temporary password')} />
              <Button
                type="submit"
                variant="primary"
                size="lg"
                block
                disabled={passwordForm.pending}
              >
                {t('Save and continue')}
              </Button>
            </form>
          ) : (
            <TotpEnroll
              onEnabled={setCodes}
              submitClassName="h-12 w-full rounded-[10px] text-[16px]"
            />
          )}
        </div>
        <Button
          variant="ghost"
          className="-mt-3 self-start text-primary"
          disabled={signOut.isPending}
          onClick={() => signOut.mutate()}
        >
          {t('Sign out')}
        </Button>
      </main>
      <PublicFooter />
    </div>
  )
}
