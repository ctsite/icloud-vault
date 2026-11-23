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
      title={t('setup.icloud.title')}
      lead={t('setup.icloud.lead')}
      markSize={40}
    >
      <EmptyState as="h2" icon={<IdCardIcon />} title={t('setup.icloud.notBuiltTitle')}>
        {t('setup.icloud.notBuiltBody')}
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
        {t('setup.icloud.finish')}
      </Button>
    </SetupLayout>
  )
}
