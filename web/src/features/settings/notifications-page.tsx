import { useTranslation } from 'react-i18next'

import { PageBody, PageHeader } from '@/components/shell/page'
import { NotificationChannels } from '@/features/me/me-page'
import { adminDescription, navLabel } from '@/i18n/labels'

/** Settings › Notifications: which notifications go out, and the channels that carry them. */
export function Component() {
  const { t } = useTranslation()
  return (
    <PageBody width="narrow">
      <PageHeader
        title={navLabel(t, 'notifications')}
        description={adminDescription(t, 'notifications')}
      />
      <NotificationChannels titleHidden />
    </PageBody>
  )
}
