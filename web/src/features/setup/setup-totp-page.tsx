import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'

import { SetupLayout } from './setup-layout'

import { useCurrentUser } from '@/api/queries'
import { Button } from '@/components/ui/button'
import { RecoveryCodesView, TotpEnroll } from '@/features/me/totp-enroll'
import { SetupPasskeyCard } from '@/features/passkeys/setup-card'

/**
 * Setup step 3: two-step verification for the super administrator, and a
 * passkey beside it (both recommended, both skippable).
 */
export function Component() {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const user = useCurrentUser()
  const [codes, setCodes] = useState<string[] | null>(null)
  const [passkey, setPasskey] = useState(false)
  const next = () => void navigate('/setup/icloud')

  return (
    <SetupLayout
      step={2}
      title={t('Set up two-step verification')}
      lead={t(
        'Recommended now: photo sites are often reachable from the internet, and signing in will also need the code from an authenticator app.',
      )}
      markSize={40}
    >
      <div className="flex flex-col gap-5 rounded-xl border border-border bg-card p-6">
        {codes ? (
          <RecoveryCodesView
            codes={codes}
            username={user.username}
            onDone={next}
            doneClassName="h-12 w-full rounded-[10px] text-[16px]"
          />
        ) : user.totp.enabled ? (
          <Button variant="primary" size="lg" block onClick={next}>
            {t('Continue')}
          </Button>
        ) : (
          <TotpEnroll
            onEnabled={setCodes}
            submitClassName="h-12 w-full rounded-[10px] text-[16px]"
          />
        )}
      </div>
      {codes ? null : <SetupPasskeyCard onAdded={() => setPasskey(true)} />}
      {codes || user.totp.enabled ? null : (
        <Button variant="ghost" className="-mt-3 self-start text-primary" onClick={next}>
          {passkey
            ? t('Continue without two-step verification')
            : t('Skip for now, set it up later in Sign-in and security')}
        </Button>
      )}
    </SetupLayout>
  )
}
