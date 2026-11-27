import { useTranslation } from 'react-i18next'

import { useCurrentUser } from '@/api/queries'
import { PageBody, PageHeader } from '@/components/shell/page'
import { Avatar } from '@/components/ui/avatar'
import { Security } from '@/features/me/me-page'
import { navLabel, roleLabel } from '@/i18n/labels'

/** Settings › Sign-in and security: the password, passkeys, two-step verification and the signed-in browsers. */
export function Component() {
  const { t } = useTranslation()
  const user = useCurrentUser()
  return (
    <PageBody width="narrow">
      <div className="flex items-center gap-3.5">
        <Avatar size="lg" name={user.displayName} colorIndex={user.avatarColor} />
        <PageHeader
          className="flex-1"
          title={navLabel(t, 'security')}
          description={t('{name}, user name {username}, {role}', {
            name: user.displayName,
            username: user.username,
            role: roleLabel(t, user.role),
          })}
        />
      </div>
      <Security titleHidden />
    </PageBody>
  )
}
