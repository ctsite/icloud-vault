import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useNavigate, useParams } from 'react-router'

import { lastSignIn } from './labels'
import { byRole, type Caller } from './rules'
import { AddUserDialog, TransferDialog } from './user-dialogs'
import { UserPanel } from './user-panel'

import { errorMessage } from '@/api/errors'
import { useCurrentUser } from '@/api/queries'
import type { UserListItem } from '@/api/types'
import { useSiteRules, useUsers } from '@/api/users'
import { PlusIcon, ShieldCheckIcon, ShieldIcon, UsersIcon } from '@/components/icons/icons'
import { PageBody, PageHeader } from '@/components/shell/page'
import { Alert } from '@/components/ui/alert'
import { Avatar } from '@/components/ui/avatar'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { StatusPill } from '@/components/ui/status'
import { Table, TableScroll, Td, Th, Tr } from '@/components/ui/table'
import { adminDescription, navLabel, roleLabel } from '@/i18n/labels'
import { formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'

function RoleBadge({ user }: { user: UserListItem }) {
  const { t } = useTranslation()
  const variant =
    user.role === 'super_admin' ? 'solid' : user.role === 'admin' ? 'brand' : 'default'
  return <Badge variant={variant}>{roleLabel(t, user.role)}</Badge>
}

function TotpState({ on }: { on: boolean }) {
  const { t } = useTranslation()
  return on ? (
    <span className="text-sm">{t('On')}</span>
  ) : (
    <span className="text-sm font-semibold text-st-warn">{t('Off')}</span>
  )
}

/** Accounts the user may view; the super administrator sees all of them. */
function Viewable({ user }: { user: UserListItem }) {
  const { t } = useTranslation()
  return <>{user.role === 'super_admin' ? t('All') : formatNumber(user.viewableAccounts)}</>
}

function UserTable({ users, selected }: { users: UserListItem[]; selected: string | undefined }) {
  const { t } = useTranslation()
  return (
    <div className="overflow-hidden rounded-xl border border-border bg-card">
      <TableScroll label={t('Users')} className="relative">
        <Table className="min-w-[720px]">
          <thead>
            <tr>
              <Th>{t('User', { context: 'column' })}</Th>
              <Th>{t('Role')}</Th>
              <Th numeric>{t('Owns')}</Th>
              <Th numeric>{t('Can view')}</Th>
              <Th>{t('Two-step verification')}</Th>
              <Th>{t('Last sign-in')}</Th>
            </tr>
          </thead>
          <tbody>
            {users.map((user) => {
              const current = user.id === selected
              return (
                <Tr key={user.id} selected={current}>
                  <Td>
                    <Link
                      to={`/admin/users/${encodeURIComponent(user.id)}`}
                      aria-current={current ? 'true' : undefined}
                      className="flex items-center gap-3"
                    >
                      <Avatar name={user.displayName} colorIndex={user.avatarColor} />
                      <span className="flex flex-col">
                        <span className="font-semibold">{user.displayName}</span>
                        <span className="text-cap text-muted-foreground">{user.username}</span>
                      </span>
                    </Link>
                  </Td>
                  <Td>
                    <span className="flex flex-wrap items-center gap-1.5">
                      <RoleBadge user={user} />
                      {user.disabled ? <StatusPill status="disabled" /> : null}
                    </span>
                  </Td>
                  <Td numeric>{formatNumber(user.ownedAccounts)}</Td>
                  <Td numeric>
                    <Viewable user={user} />
                  </Td>
                  <Td>
                    <TotpState on={user.totpEnabled} />
                  </Td>
                  <Td className="text-sm text-muted-foreground tabular-nums">
                    {lastSignIn(t, user.lastLoginAt)}
                  </Td>
                </Tr>
              )
            })}
          </tbody>
        </Table>
      </TableScroll>
    </div>
  )
}

/** Phones: one card per user, leading to the user's page. */
function UserCards({ users }: { users: UserListItem[] }) {
  const { t } = useTranslation()
  return (
    <ul className="flex flex-col gap-2.5" aria-label={t('Users')}>
      {users.map((user) => (
        <li
          key={user.id}
          className="relative flex flex-col gap-3 rounded-xl border border-border bg-card p-4"
        >
          <div className="flex items-center gap-3">
            <Avatar name={user.displayName} colorIndex={user.avatarColor} />
            <div className="flex min-w-0 flex-1 flex-col">
              {/* The whole card is the link's target; its name is the user's. */}
              <Link
                to={`/admin/users/${encodeURIComponent(user.id)}`}
                className="text-sm font-semibold after:absolute after:inset-0 after:rounded-xl"
              >
                {user.displayName}
              </Link>
              <span className="text-cap text-muted-foreground">{user.username}</span>
            </div>
            <span className="flex flex-wrap justify-end gap-1.5">
              <RoleBadge user={user} />
              {user.disabled ? <StatusPill status="disabled" /> : null}
            </span>
          </div>
          <dl className="grid grid-cols-[minmax(96px,max-content)_minmax(0,1fr)] gap-x-4 gap-y-2 text-[14px] leading-[22px]">
            <dt className="text-muted-foreground">{t('Owns')}</dt>
            <dd className="m-0 tabular-nums">{formatNumber(user.ownedAccounts)}</dd>
            <dt className="text-muted-foreground">{t('Can view')}</dt>
            <dd className="m-0 tabular-nums">
              <Viewable user={user} />
            </dd>
            <dt className="text-muted-foreground">{t('Two-step verification')}</dt>
            <dd className="m-0">
              <TotpState on={user.totpEnabled} />
            </dd>
            <dt className="text-muted-foreground">{t('Last sign-in')}</dt>
            <dd className="m-0 tabular-nums">{lastSignIn(t, user.lastLoginAt)}</dd>
          </dl>
        </li>
      ))}
    </ul>
  )
}

/** The rule about the super administrator, and the transfer for its holder. */
function SuperAdminNote({ users, caller }: { users: UserListItem[]; caller: Caller }) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  const holder = users.find((u) => u.role === 'super_admin')
  if (!holder) return null
  return (
    <Alert tone="neutral" icon={<ShieldIcon />} className="flex-wrap items-center">
      <p className="min-w-0 flex-[1_1_240px] text-sm">
        {t(
          'There is one super administrator, who sees the photos of every iCloud account. Other administrators add themselves as viewers to see photos, and that is written to the audit log. Only {name} can hand this role to someone else.',
          { name: holder.displayName },
        )}
      </p>
      {holder.id === caller.id ? (
        <>
          <Button size="sm" onClick={() => setOpen(true)}>
            {t('Transfer super administrator')}
          </Button>
          <TransferDialog open={open} onOpenChange={setOpen} caller={caller} users={users} />
        </>
      ) : null}
    </Alert>
  )
}

/** Two instance settings that decide how users sign in and link accounts (changed in System settings). */
function SiteRulesNote({ users }: { users: UserListItem[] }) {
  const { t } = useTranslation()
  const rules = useSiteRules().data
  if (!rules) return null
  const without = users.filter((u) => !u.totpEnabled && !u.disabled).length
  return (
    <div className="flex flex-wrap items-start gap-3 rounded-xl border border-border bg-card px-4 py-3.5">
      <ShieldCheckIcon className="mt-0.5 shrink-0 text-muted-foreground" />
      <div className="flex min-w-0 flex-[1_1_240px] flex-col gap-0.5 text-sm">
        <p>
          {rules.requireTotp
            ? t('Two-step verification is required for everyone.')
            : without > 0
              ? t("Two-step verification is optional; {count} users haven't turned it on.", {
                  count: without,
                  defaultValue_one:
                    "Two-step verification is optional; {count} user hasn't turned it on.",
                })
              : t('Two-step verification is optional.')}
        </p>
        <p className="text-muted-foreground">
          {rules.usersMayLinkAccounts
            ? t('Users may link their own iCloud accounts.')
            : t('Only administrators link iCloud accounts.')}
        </p>
      </div>
      <Button variant="link" asChild className="self-center max-md:h-11">
        <Link to="/admin/system/security">{t('Change in System settings')}</Link>
      </Button>
    </div>
  )
}

/** Administration › Users and access (`/admin/users`, `/admin/users/:id`). */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const navigate = useNavigate()
  const { id } = useParams()
  const me = useCurrentUser()
  const users = useUsers()
  const [adding, setAdding] = useState(false)
  const caller: Caller = { id: me.id, role: me.role }
  const list = byRole(users.data?.items ?? [])
  const title = navLabel(t, 'users')
  const toList = () => void navigate('/admin/users')

  const add = (
    <>
      {desktop ? (
        <Button variant="primary" onClick={() => setAdding(true)}>
          <PlusIcon />
          {t('Add user')}
        </Button>
      ) : (
        <Button
          variant="primary"
          size="touch"
          aria-label={t('Add user')}
          onClick={() => setAdding(true)}
        >
          <PlusIcon />
        </Button>
      )}
      <AddUserDialog
        open={adding}
        onOpenChange={setAdding}
        onAdded={(added) => void navigate(`/admin/users/${encodeURIComponent(added)}`)}
      />
    </>
  )

  if (users.isError) {
    return (
      <PageBody>
        <PageHeader
          title={title}
          back={{ to: '/admin', label: t('Administration') }}
          bell={desktop}
        />
        <ErrorState
          as="h2"
          title={t("The users couldn't be loaded")}
          action={
            <Button size="sm" onClick={() => void users.refetch()}>
              {t('Try again')}
            </Button>
          }
        >
          {errorMessage(t, users.error)}
        </ErrorState>
      </PageBody>
    )
  }

  const notFound = (
    <EmptyState as="h2" icon={<UsersIcon />} title={t("That user wasn't found")}>
      {t('They may have been deleted.')}
    </EmptyState>
  )

  // Phones: a user's own page.
  if (!desktop && id) {
    const user = list.find((u) => u.id === id)
    return (
      <PageBody>
        <PageHeader
          title={user?.displayName ?? title}
          back={{ to: '/admin/users', label: title }}
          bell={false}
        />
        {users.isPending ? (
          <Skeleton className="h-64 rounded-xl" />
        ) : user ? (
          <UserPanel user={user} users={list} caller={caller} onDeleted={toList} />
        ) : (
          notFound
        )}
      </PageBody>
    )
  }

  const selected = list.find((u) => u.id === (id ?? list[0]?.id))
  return (
    <PageBody>
      <PageHeader
        title={title}
        description={adminDescription(t, 'users')}
        back={{ to: '/admin', label: t('Administration') }}
        bell={desktop}
        actions={add}
      />
      {users.isPending ? (
        <Skeleton className="h-72 rounded-xl" />
      ) : desktop ? (
        <div className="flex flex-wrap items-start gap-6">
          <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-3">
            <UserTable users={list} selected={selected?.id} />
            <SuperAdminNote users={list} caller={caller} />
            <SiteRulesNote users={list} />
          </div>
          <div className="flex min-w-0 flex-[1_1_360px] flex-col">
            {selected ? (
              <UserPanel
                key={selected.id}
                user={selected}
                users={list}
                caller={caller}
                onDeleted={toList}
              />
            ) : (
              notFound
            )}
          </div>
        </div>
      ) : (
        <>
          <UserCards users={list} />
          <SuperAdminNote users={list} caller={caller} />
          <SiteRulesNote users={list} />
        </>
      )}
    </PageBody>
  )
}
