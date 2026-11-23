import { useTranslation } from 'react-i18next'
import { useSearchParams } from 'react-router'

import { useAccounts } from '@/api/queries'
import type { AccountSummary } from '@/api/types'
import { ChevronDownIcon } from '@/components/icons/icons'
import { Avatar, AvatarStack } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { Chip } from '@/components/ui/chip'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { selectTriggerClass } from '@/components/ui/select'
import { cn } from '@/lib/utils'

/**
 * The account filter lives in the address (`?account=`), so it survives
 * reloads and links. An account the user does not see counts as all.
 */
export function useAccountFilter(): [string | null, (id: string | null) => void] {
  const [params, setParams] = useSearchParams()
  const accounts = useVisibleAccounts()
  const asked = params.get('account')
  const value = accounts.some((a) => a.id === asked) ? asked : null
  return [
    value,
    (id) =>
      setParams(
        (current) => {
          const next = new URLSearchParams(current)
          if (id) next.set('account', id)
          else next.delete('account')
          return next
        },
        { replace: true },
      ),
  ]
}

/** The accounts whose photos the user sees (a disabled account's photos stay in the vault). */
function useVisibleAccounts(): AccountSummary[] {
  return useAccounts().data?.items.filter((a) => a.access !== 'none') ?? []
}

/** Top bar version: a select-like button with the accounts' avatars. */
export function AccountFilterMenu({ className }: { className?: string }) {
  const { t } = useTranslation()
  const accounts = useVisibleAccounts()
  const [value, setValue] = useAccountFilter()
  const selected = accounts.find((a) => a.id === value) ?? null
  if (accounts.length < 2) return null
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button type="button" className={cn(selectTriggerClass, 'min-w-[200px]', className)}>
          <span className="inline-flex items-center gap-2">
            <span className="sr-only">
              {t('Filter by iCloud account: {selection}', {
                selection: selected ? selected.name : t('All iCloud accounts'),
              })}
            </span>
            {selected ? (
              <Avatar
                size="sm"
                name={selected.owner.displayName}
                colorIndex={selected.owner.avatarColor}
              />
            ) : (
              <AvatarStack>
                {accounts.slice(0, 3).map((account) => (
                  <Avatar
                    key={account.id}
                    size="sm"
                    name={account.owner.displayName}
                    colorIndex={account.owner.avatarColor}
                  />
                ))}
              </AvatarStack>
            )}
            <span aria-hidden="true">{selected ? selected.name : t('All iCloud accounts')}</span>
          </span>
          <ChevronDownIcon size={16} />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuRadioGroup
          value={value ?? 'all'}
          onValueChange={(next) => setValue(next === 'all' ? null : next)}
        >
          <DropdownMenuRadioItem value="all">{t('All iCloud accounts')}</DropdownMenuRadioItem>
          {accounts.map((account) => (
            <DropdownMenuRadioItem key={account.id} value={account.id}>
              <Avatar
                size="sm"
                name={account.owner.displayName}
                colorIndex={account.owner.avatarColor}
              />
              {account.name}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** Timeline version: chips under the page title (selected chip inverted). */
export function AccountFilterChips() {
  const { t } = useTranslation()
  const accounts = useVisibleAccounts()
  const [value, setValue] = useAccountFilter()
  if (accounts.length < 2) return null
  return (
    <div role="group" aria-label={t('Filter by iCloud account')} className="flex flex-wrap gap-2">
      <Chip pressed={value === null} onClick={() => setValue(null)}>
        {t('All')}
      </Chip>
      {accounts.map((account) => (
        <Chip
          key={account.id}
          withAvatar
          pressed={value === account.id}
          onClick={() => setValue(account.id)}
        >
          <Avatar
            size="sm"
            name={account.owner.displayName}
            colorIndex={account.owner.avatarColor}
          />
          {account.name}
        </Chip>
      ))}
    </div>
  )
}

/** Phone version: a ghost button in the page header that opens the same list. */
export function AccountFilterButton() {
  const { t } = useTranslation()
  const accounts = useVisibleAccounts()
  const [value, setValue] = useAccountFilter()
  const selected = accounts.find((a) => a.id === value) ?? null
  if (accounts.length < 2) return null
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button variant="ghost" className="h-11 gap-1.5 px-2.5">
          <span className="sr-only">
            {t('Filter by iCloud account: {selection}', {
              selection: selected ? selected.name : t('All accounts'),
            })}
          </span>
          <span aria-hidden="true" className="max-w-[9rem] truncate">
            {selected ? selected.name : t('All accounts')}
          </span>
          <ChevronDownIcon size={16} />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuRadioGroup
          value={value ?? 'all'}
          onValueChange={(next) => setValue(next === 'all' ? null : next)}
        >
          <DropdownMenuRadioItem value="all" className="min-h-11">
            {t('All iCloud accounts')}
          </DropdownMenuRadioItem>
          {accounts.map((account) => (
            <DropdownMenuRadioItem key={account.id} value={account.id} className="min-h-11">
              <Avatar
                size="sm"
                name={account.owner.displayName}
                colorIndex={account.owner.avatarColor}
              />
              {account.name}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}
