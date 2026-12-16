/**
 * The administration overview's "Storage": one card per disk, in the
 * server's order (the backup roots first), and one for each backup root whose
 * disk can't be read.
 */
import { DiskCard, UnreadableDisk } from './disk-card'

import type { AccountSummary, StorageSummary } from '@/api/types'
import { useIsDesktop } from '@/lib/hooks'

export function DiskList({
  summary,
  accounts,
}: {
  summary: StorageSummary & { disks: NonNullable<StorageSummary['disks']> }
  accounts: readonly AccountSummary[]
}) {
  const desktop = useIsDesktop()
  const unreadable = summary.roots.filter((root) => root.totalBytes <= 0)
  return (
    <div className="flex flex-col gap-4">
      {summary.disks.map((disk) => (
        <DiskCard
          key={disk.paths.map((p) => p.path).join('\n')}
          disk={disk}
          accounts={accounts}
          desktop={desktop}
        />
      ))}
      {unreadable.map((root) => (
        <UnreadableDisk
          key={root.path}
          path={root.path}
          usedBytes={root.accounts.reduce((sum, a) => sum + a.usedBytes, 0)}
        />
      ))}
    </div>
  )
}
