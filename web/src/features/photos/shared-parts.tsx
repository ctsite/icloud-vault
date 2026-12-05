/**
 * Parts the shared album pages share: the people of an album (not users of
 * this website, so neutral circles rather than the users' colours), the
 * "not shared now" mark (the words are in shared-text.ts).
 */
import { useTranslation } from 'react-i18next'

import type { AccountSummary } from '@/api/types'
import { PersonIcon, UnsharedIcon } from '@/components/icons/icons'
import { AvatarStack } from '@/components/ui/avatar'
import { cn } from '@/lib/utils'

import { AccountMark } from './album-parts'

/**
 * Someone of a shared album: a grey circle with the first character of the
 * name, or a person's outline when iCloud gave no name.
 */
export function SharedPerson({
  name,
  size = 'default',
  className,
}: {
  name: string | null
  size?: 'default' | 'xs'
  className?: string
}) {
  const initial = name ? (Array.from(name.trim())[0] ?? '?') : null
  return (
    <span
      aria-hidden="true"
      data-initial={initial ? initial.toLocaleUpperCase() : undefined}
      className={cn(
        'inline-grid shrink-0 place-items-center rounded-full bg-muted-2 font-semibold text-foreground',
        initial && 'before:content-[attr(data-initial)]',
        size === 'xs' ? 'size-[18px] text-[10px]' : 'size-6 text-[11px]',
        className,
      )}
    >
      {initial ? null : <PersonIcon size={size === 'xs' ? 12 : 14} />}
    </span>
  )
}

/** The accounts an album is in, as their owners' avatars (overlapping when more than one). */
export function AccountMarks({
  accounts,
  className,
}: {
  accounts: readonly AccountSummary[]
  className?: string
}) {
  if (accounts.length === 0) return null
  if (accounts.length === 1) return <AccountMark account={accounts[0]} className={className} />
  return (
    <AvatarStack className="[&>*]:shadow-[0_0_0_1.5px_var(--background)]">
      {accounts.map((account) => (
        <AccountMark key={account.id} account={account} className={className} />
      ))}
    </AvatarStack>
  )
}

/** The mark on a cover of an album no copy of which is shared now. */
export function UnsharedMark() {
  const { t } = useTranslation()
  return (
    <span
      title={t('Not shared now')}
      aria-hidden="true"
      className="absolute top-2 left-2 inline-grid size-7 place-items-center rounded-full bg-black/56 text-white shadow-[0_0_0_1px_rgb(255_255_255/0.32)]"
    >
      <UnsharedIcon size={16} />
    </span>
  )
}

/** The pill beside an album's title while it is not shared now. */
export function UnsharedPill({ className }: { className?: string }) {
  const { t } = useTranslation()
  return (
    <span
      className={cn(
        'inline-flex h-7 shrink-0 items-center gap-1.5 rounded-full bg-muted px-3 text-[13.5px] font-semibold whitespace-nowrap text-muted-foreground',
        className,
      )}
    >
      <UnsharedIcon size={16} />
      {t('Not shared now')}
    </span>
  )
}
