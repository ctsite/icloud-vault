import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'

import { SetupLayout } from './setup-layout'

import { setupContinuesKey } from '@/api/queries'
import { IdCardIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { EmptyState } from '@/components/ui/states'

/** Setup step 4: the first iCloud account. Linking is not built yet; the step says so. */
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
      <EmptyState
        as="h2"
        icon={<IdCardIcon />}
        title={t("Linking an iCloud account isn't ready yet")}
      >
        {t(
          "This version can't link iCloud accounts from the website yet. Finish setup now and add accounts under Administration › iCloud accounts in a later version.",
        )}
      </EmptyState>
      <Button
        variant="primary"
        size="lg"
        block
        onClick={() => {
          try {
            window.sessionStorage.removeItem(setupContinuesKey)
          } catch {
            // Nothing to clear.
          }
          void navigate('/', { replace: true })
        }}
      >
        {t('Finish setup and go to Photos')}
      </Button>
    </SetupLayout>
  )
}
