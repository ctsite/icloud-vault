import { useTranslation } from 'react-i18next'

import { TokensSection } from './tokens'
import { WebhooksSection } from './webhooks'

import { PageBody, PageHeader } from '@/components/shell/page'
import { useActing } from '@/features/acting/acting'
import { ReturnButton } from '@/features/acting/acting-bar'
import { ActingIcon } from '@/features/acting/acting-icon'
import { adminDescription, navLabel } from '@/i18n/labels'

/** Administration › Integrations: webhooks with their delivery logs, and API tokens. */
export function Component() {
  const { t } = useTranslation()
  const acting = useActing()
  return (
    <PageBody className="md:gap-8">
      <PageHeader
        title={navLabel(t, 'integrations')}
        description={adminDescription(t, 'integrations')}
      />
      {acting ? (
        // Read-only while signed in as someone: tokens and webhooks hand data to other services.
        <div className="flex flex-wrap items-center gap-3 rounded-xl bg-muted px-[18px] py-4">
          <ActingIcon size={20} className="shrink-0 self-start text-muted-foreground" />
          <div className="flex min-w-0 flex-[1_1_320px] flex-col gap-1">
            <p className="text-md">
              {t('While signed in as {name}, integrations are read-only', {
                name: acting.person.displayName,
              })}
            </p>
            <p className="text-sm text-muted-foreground">
              {t(
                "API tokens and webhooks can't be created, changed or revoked in their name, and no test events or deliveries go out, not even for those you made. Tokens and webhooks hand photos and data to other services: set them up in your own account.",
              )}
            </p>
          </div>
          <ReturnButton className="rounded-full" />
        </div>
      ) : null}
      <WebhooksSection />
      <TokensSection />
    </PageBody>
  )
}
