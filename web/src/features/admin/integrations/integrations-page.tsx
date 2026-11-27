import { useTranslation } from 'react-i18next'

import { TokensSection } from './tokens'
import { WebhooksSection } from './webhooks'

import { PageBody, PageHeader } from '@/components/shell/page'
import { adminDescription, navLabel } from '@/i18n/labels'

/** Administration › Integrations: webhooks with their delivery logs, and API tokens. */
export function Component() {
  const { t } = useTranslation()
  return (
    <PageBody className="md:gap-8">
      <PageHeader
        title={navLabel(t, 'integrations')}
        description={adminDescription(t, 'integrations')}
      />
      <WebhooksSection />
      <TokensSection />
    </PageBody>
  )
}
