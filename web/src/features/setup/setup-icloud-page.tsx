import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'

import { SetupLayout } from './setup-layout'

import { setupContinuesKey } from '@/api/queries'
import { IdCardIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'

/** Setup is over once the person leaves step 4 (for Photos or for the link flow). */
function endSetup() {
  try {
    window.sessionStorage.removeItem(setupContinuesKey)
  } catch {
    // Nothing to clear.
  }
}

/** Setup step 4: the first iCloud account, linked in the link flow, or skipped. */
export function Component() {
  const { t } = useTranslation()
  const navigate = useNavigate()
  return (
    <SetupLayout
      step={3}
      title={t('Add the first iCloud account')}
      lead={t(
        'Once an iCloud account is linked, its photos start syncing to this host. You can skip this and add one later under Administration › iCloud accounts.',
      )}
      markSize={40}
    >
      <div className="flex flex-col gap-5 rounded-xl border border-border bg-card p-6">
        <div className="flex items-start gap-3.5">
          <span className="grid size-10 flex-none place-items-center rounded-[10px] bg-primary-soft text-primary-soft-foreground">
            <IdCardIcon />
          </span>
          <div className="flex flex-col gap-1">
            <h2 className="text-md">{t('Link an iCloud account')}</h2>
            <p className="text-sm text-muted-foreground">
              {t(
                'Sign in to Apple with the code from a trusted device, choose a backup folder, and start the first sync. It takes a few minutes.',
              )}
            </p>
          </div>
        </div>
        <Button
          variant="primary"
          size="lg"
          block
          onClick={() => {
            endSetup()
            void navigate('/link?from=setup')
          }}
        >
          {t('Link an iCloud account')}
        </Button>
      </div>
      <Button
        variant="ghost"
        className="-mt-3 self-start text-primary"
        onClick={() => {
          endSetup()
          void navigate('/', { replace: true })
        }}
      >
        {t('Skip for now and go to Photos')}
      </Button>
    </SetupLayout>
  )
}
