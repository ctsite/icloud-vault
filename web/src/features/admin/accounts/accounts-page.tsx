import { useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useSearchParams } from 'react-router'

import {
  accountFilters,
  countByFilter,
  downloadPercent,
  formatComing,
  formatPast,
  inFilter,
  matchesQuery,
  type AccountFilter,
} from './format'
import { useDialogs } from './hooks'
import { RemoveAccountDialog, TrustText, TurnOffDialog } from './shared'
import { filterLabel, nextLine } from './text'

import { useManagedAccounts, useSyncControl, useUpdateAccount } from '@/api/accounts'
import { errorMessage } from '@/api/errors'
import { useSuperAdministrator } from '@/api/queries'
import type { AccountSummary } from '@/api/types'
import {
  IdCardIcon,
  InfoCircleIcon,
  MoreIcon,
  PlusIcon,
  SearchIcon,
} from '@/components/icons/icons'
import { PageBody, PageHeader } from '@/components/shell/page'
import { Alert } from '@/components/ui/alert'
import { PersonAvatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Progress } from '@/components/ui/progress'
import { SegmentedControl } from '@/components/ui/segmented'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { StatusPill } from '@/components/ui/status'
import { Table, TableScroll, Td, Th } from '@/components/ui/table'
import { toast } from '@/components/ui/toast'
import { adminDescription, joinNames, navLabel } from '@/i18n/labels'
import { formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { ownerName } from '@/lib/owner'
import { cn } from '@/lib/utils'

function detailPath(account: AccountSummary): string {
  return `/admin/accounts/${encodeURIComponent(account.id)}`
}

function verifyPath(account: AccountSummary): string {
  return `/accounts/${encodeURIComponent(account.id)}/verify`
}

/** The account's name and Apple ID, linking to its page. */
function AccountName({ account }: { account: AccountSummary }) {
  return (
    <Link to={detailPath(account)} className="flex min-w-0 items-center gap-3 hover:underline">
      <PersonAvatar person={account.owner} />
      <span className="flex min-w-0 flex-col">
        <span className="truncate font-semibold">{account.name}</span>
        <span className="truncate text-cap text-muted-foreground">{account.appleId}</span>
      </span>
    </Link>
  )
}

function StatusCell({ account }: { account: AccountSummary }) {
  const { t } = useTranslation()
  const sync = account.sync
  const percent = sync ? downloadPercent(sync) : null
  return (
    <span className="flex flex-col items-start gap-1.5">
      <StatusPill status={account.status} />
      {sync ? (
        <Progress
          value={percent ?? 0}
          tone="sync"
          className="w-[120px]"
          label={t('Sync progress of {name}', { name: account.name })}
          valueText={
            sync.total !== null
              ? t('{done} of {total}', {
                  done: formatNumber(sync.done),
                  total: formatNumber(sync.total),
                })
              : t('Listing items')
          }
        />
      ) : null}
    </span>
  )
}

function LastAndNext({ account }: { account: AccountSummary }) {
  const { t } = useTranslation()
  const first =
    account.lastSuccessAt !== null
      ? formatPast(account.lastSuccessAt)
      : account.sync
        ? t('First sync')
        : t('No sync yet')
  return (
    <span className="flex flex-col">
      <span className="tabular-nums">{first}</span>
      <span className="text-cap text-muted-foreground tabular-nums">
        {nextLine(t, account, (value) => formatComing(value))}
      </span>
    </span>
  )
}

function Viewers({ account }: { account: AccountSummary }) {
  const { t, i18n } = useTranslation()
  if (account.viewers.length === 0) {
    return <span className="text-muted-foreground">{t('None')}</span>
  }
  return (
    <span>
      {joinNames(
        i18n.language,
        account.viewers.map((v) => v.displayName),
      )}
    </span>
  )
}

/** The row's own action (sign in again, retry, turn on), its menu and their dialogs. */
function useRowActions(
  account: AccountSummary,
  onError: (message: string | null) => void,
  block: boolean,
) {
  const { t } = useTranslation()
  const sync = useSyncControl(account.id)
  const update = useUpdateAccount(account.id)
  const dialogs = useDialogs<'off' | 'remove'>()
  const more = useRef<HTMLButtonElement>(null)
  const busy = sync.isPending || update.isPending

  const start = () => {
    onError(null)
    sync.mutate('start', {
      onSuccess: () => toast({ title: t('{name} is syncing.', { name: account.name }) }),
      onError: (error) => onError(errorMessage(t, error)),
    })
  }
  const turnOn = () => {
    onError(null)
    update.mutate(
      { enabled: true },
      {
        onSuccess: () => toast({ title: t('{name} is turned on.', { name: account.name }) }),
        onError: (error) => onError(errorMessage(t, error)),
      },
    )
  }
  const size = block ? 'lg' : 'sm'
  const main =
    account.status === 'needs_reauth' ? (
      <Button size={size} block={block} asChild>
        <Link to={verifyPath(account)}>{t('Sign in again')}</Link>
      </Button>
    ) : account.status === 'error' && !account.sync ? (
      <Button size={size} block={block} disabled={busy} onClick={start}>
        {t('Retry')}
      </Button>
    ) : account.status === 'disabled' ? (
      <Button size={size} block={block} disabled={busy} onClick={turnOn}>
        {t('Turn on')}
      </Button>
    ) : null

  const canStart =
    !account.sync &&
    (account.status === 'ok' || account.status === 'new' || account.status === 'error')
  const menu = (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          ref={more}
          variant="ghost"
          size="icon-sm"
          aria-label={t('More actions for {name}', { name: account.name })}
        >
          <MoreIcon size={18} />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuItem asChild>
          <Link to={detailPath(account)}>{t('Open')}</Link>
        </DropdownMenuItem>
        {canStart ? (
          <DropdownMenuItem disabled={busy} onSelect={start}>
            {t('Sync now')}
          </DropdownMenuItem>
        ) : null}
        {account.status !== 'disabled' && account.status !== 'needs_reauth' ? (
          <DropdownMenuItem asChild>
            <Link to={verifyPath(account)}>{t('Sign in again')}</Link>
          </DropdownMenuItem>
        ) : null}
        <DropdownMenuSeparator />
        {account.status === 'disabled' ? null : (
          <DropdownMenuItem onSelect={() => dialogs.open('off', more.current)}>
            {t('Turn off…')}
          </DropdownMenuItem>
        )}
        <DropdownMenuItem
          className="text-st-err"
          onSelect={() => dialogs.open('remove', more.current)}
        >
          {t('Remove…')}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  )
  const modals = (
    <>
      <TurnOffDialog account={account} {...dialogs.props('off')} />
      <RemoveAccountDialog account={account} {...dialogs.props('remove')} />
    </>
  )
  return { main, menu, dialogs: modals }
}

function TableRow({
  account,
  onError,
}: {
  account: AccountSummary
  onError: (message: string | null) => void
}) {
  const { t } = useTranslation()
  const { main, menu, dialogs } = useRowActions(account, onError, false)
  return (
    <tr>
      <Td className="max-w-[300px]">
        <AccountName account={account} />
      </Td>
      <Td>
        <StatusCell account={account} />
      </Td>
      <Td className={cn('whitespace-nowrap', !account.owner && 'text-muted-foreground')}>
        {ownerName(t, account.owner)}
      </Td>
      <Td className="whitespace-nowrap">
        <Viewers account={account} />
      </Td>
      <Td numeric>{formatNumber(account.itemCount)}</Td>
      <Td>
        <LastAndNext account={account} />
      </Td>
      <Td className="whitespace-nowrap">
        <TrustText status={account.status} trustExpiresAt={account.trustExpiresAt} />
      </Td>
      <Td className="text-right whitespace-nowrap">
        <span className="inline-flex items-center justify-end gap-1">
          {main}
          {menu}
        </span>
        {dialogs}
      </Td>
    </tr>
  )
}

function Card({
  account,
  onError,
}: {
  account: AccountSummary
  onError: (message: string | null) => void
}) {
  const { t } = useTranslation()
  const { main, menu, dialogs } = useRowActions(account, onError, true)
  return (
    <li className="flex flex-col gap-3 rounded-xl border border-border bg-card p-4">
      <div className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <AccountName account={account} />
        </div>
        {menu}
      </div>
      <StatusCell account={account} />
      <dl className="grid grid-cols-[minmax(96px,max-content)_minmax(0,1fr)] gap-x-4 gap-y-2 text-[14px] leading-[22px]">
        <dt className="text-muted-foreground">{t('Owner')}</dt>
        <dd className={cn('m-0', !account.owner && 'text-muted-foreground')}>
          {ownerName(t, account.owner)}
        </dd>
        <dt className="text-muted-foreground">{t('Viewers')}</dt>
        <dd className="m-0">
          <Viewers account={account} />
        </dd>
        <dt className="text-muted-foreground">{t('Items')}</dt>
        <dd className="m-0 tabular-nums">{formatNumber(account.itemCount)}</dd>
        <dt className="text-muted-foreground">{t('Last success')}</dt>
        <dd className="m-0">
          <LastAndNext account={account} />
        </dd>
        <dt className="text-muted-foreground">{t('Trust expires')}</dt>
        <dd className="m-0">
          <TrustText status={account.status} trustExpiresAt={account.trustExpiresAt} />
        </dd>
      </dl>
      {main}
      {dialogs}
    </li>
  )
}

function AccountsTable({
  accounts,
  onError,
}: {
  accounts: AccountSummary[]
  onError: (message: string | null) => void
}) {
  const { t } = useTranslation()
  return (
    <TableScroll
      label={t('iCloud accounts')}
      className="relative rounded-xl border border-border bg-card"
    >
      <Table className="min-w-[980px]">
        <thead>
          <tr>
            <Th>{t('iCloud account')}</Th>
            <Th>{t('Status')}</Th>
            <Th>{t('Owner')}</Th>
            <Th>{t('Viewers')}</Th>
            <Th numeric>{t('Items')}</Th>
            <Th>{t('Last success / next run')}</Th>
            <Th>{t('Trust expires')}</Th>
            <Th>
              <span className="sr-only">{t('Actions')}</span>
            </Th>
          </tr>
        </thead>
        <tbody>
          {accounts.map((account) => (
            <TableRow key={account.id} account={account} onError={onError} />
          ))}
        </tbody>
      </Table>
    </TableScroll>
  )
}

/** Phones: one card per account (tables become card lists). */
function AccountCards({
  accounts,
  onError,
}: {
  accounts: AccountSummary[]
  onError: (message: string | null) => void
}) {
  const { t } = useTranslation()
  return (
    <ul className="flex flex-col gap-2.5" aria-label={t('iCloud accounts')}>
      {accounts.map((account) => (
        <Card key={account.id} account={account} onError={onError} />
      ))}
    </ul>
  )
}

/** Administration › iCloud accounts: every account, its status and what to do about it. */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const accounts = useManagedAccounts()
  const superAdmin = useSuperAdministrator()
  const [params, setParams] = useSearchParams()
  const filterParam = params.get('filter')
  const filter: AccountFilter = accountFilters.includes(filterParam as AccountFilter)
    ? (filterParam as AccountFilter)
    : 'all'
  const [query, setQuery] = useState('')
  const [actionError, setActionError] = useState<string | null>(null)

  const setFilter = (next: AccountFilter) =>
    setParams(
      (current) => {
        const copy = new URLSearchParams(current)
        if (next === 'all') copy.delete('filter')
        else copy.set('filter', next)
        return copy
      },
      { replace: true },
    )

  const items = accounts.data?.items ?? []
  const counts = countByFilter(items)
  const shown = items.filter((a) => inFilter(a, filter) && matchesQuery(a, query))
  const addLabel = t('Add iCloud account')

  return (
    <PageBody className="md:gap-5">
      <PageHeader
        title={navLabel(t, 'accounts')}
        description={adminDescription(t, 'accounts')}
        back={{ to: '/admin', label: t('Administration') }}
        bell={desktop}
        actions={
          desktop ? (
            <Button variant="primary" asChild>
              <Link to="/link?admin=1">
                <PlusIcon />
                {addLabel}
              </Link>
            </Button>
          ) : (
            <Button variant="ghost" size="touch" asChild>
              <Link to="/link?admin=1" aria-label={addLabel}>
                <PlusIcon size={24} />
              </Link>
            </Button>
          )
        }
      />
      {accounts.isPending ? (
        <Skeleton className="h-80 rounded-xl" />
      ) : accounts.isError ? (
        <ErrorState
          as="h2"
          title={t("The iCloud accounts couldn't be loaded")}
          action={
            <Button size="sm" onClick={() => void accounts.refetch()}>
              {t('Try again')}
            </Button>
          }
        >
          {errorMessage(t, accounts.error)}
        </ErrorState>
      ) : items.length === 0 ? (
        <EmptyState
          as="h2"
          icon={<IdCardIcon />}
          title={t('No iCloud accounts yet')}
          className="py-12"
          action={
            <Button size="sm" asChild>
              <Link to="/link?admin=1">{addLabel}</Link>
            </Button>
          }
        >
          {t(
            'Add one for anyone who signs in here. The verification code goes to their trusted devices.',
          )}
        </EmptyState>
      ) : (
        <>
          <div className="flex flex-wrap items-center gap-3">
            <SegmentedControl<AccountFilter>
              aria-label={t('Filter by status')}
              value={filter}
              onValueChange={setFilter}
              className="max-w-full overflow-x-auto"
              size={desktop ? 'default' : 'touch'}
              options={accountFilters.map((key) => ({
                value: key,
                label: (
                  <>
                    {filterLabel(t, key)}{' '}
                    <span className="tabular-nums">{formatNumber(counts[key])}</span>
                  </>
                ),
              }))}
            />
            <div className="relative flex w-full items-center md:ml-auto md:w-[300px]">
              <label htmlFor="accounts-search" className="sr-only">
                {t('Search iCloud accounts')}
              </label>
              <SearchIcon
                size={18}
                className="pointer-events-none absolute left-3 text-faint-foreground"
              />
              <input
                id="accounts-search"
                type="search"
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                placeholder={t('Name, Apple ID or owner')}
                className="h-12 w-full min-w-0 rounded-[10px] border border-input bg-card pr-3 pl-[38px] text-[16px] text-foreground md:h-10 md:rounded-lg md:text-[15px]"
              />
            </div>
          </div>
          {actionError ? (
            <Alert tone="err" role="alert">
              <span>{actionError}</span>
            </Alert>
          ) : null}
          {shown.length === 0 ? (
            <EmptyState
              as="h2"
              icon={<SearchIcon />}
              title={t('No iCloud account matches')}
              action={
                <Button
                  size="sm"
                  onClick={() => {
                    setQuery('')
                    setFilter('all')
                  }}
                >
                  {t('Show all')}
                </Button>
              }
            >
              {t('Try another filter or search.')}
            </EmptyState>
          ) : desktop ? (
            <AccountsTable accounts={shown} onError={setActionError} />
          ) : (
            <AccountCards accounts={shown} onError={setActionError} />
          )}
          {superAdmin ? (
            <p className="flex items-start gap-1.5 text-cap text-muted-foreground">
              <InfoCircleIcon size={16} className="mt-0.5 shrink-0" />
              <span>
                {t('The super administrator, {name}, can see the photos of every iCloud account.', {
                  name: superAdmin.displayName,
                })}
              </span>
            </p>
          ) : null}
        </>
      )}
    </PageBody>
  )
}
