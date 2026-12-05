import { useTranslation } from 'react-i18next'

import type { AccountStatus } from '@/api/types'
import { Pill, StatusPill } from '@/components/ui/status'

/**
 * An account's status, or what its folders are doing when that is what holds
 * its syncing: moving (an owner change moves at once, so its wait counts), or
 * stuck half way (it doesn't sync until someone puts the folders right). A
 * failed move isn't shown here: the account syncs in its old place.
 */
export function AccountPill({
  account,
  size,
}: {
  account: {
    status: AccountStatus
    folderMove: { state: string; cause: string } | null
  }
  size?: 'default' | 'lg'
}) {
  const { t } = useTranslation()
  const move = account.folderMove
  if (move?.state === 'moving' || (move?.state === 'waiting' && move.cause === 'owner')) {
    return (
      <Pill tone="sync" size={size}>
        {t('Moving folders')}
      </Pill>
    )
  }
  if (move?.state === 'stuck') {
    return (
      <Pill tone="err" size={size}>
        {t('Not syncing', { context: 'folders' })}
      </Pill>
    )
  }
  return <StatusPill status={account.status} size={size} />
}
