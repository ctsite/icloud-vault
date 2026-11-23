import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useSearchParams } from 'react-router'

import {
  actorLabel,
  detailValue,
  entryText,
  entryTone,
  exactTime,
  kindLabel,
  listTime,
  rangeLabel,
  rangeLength,
  type AuditRange,
} from './audit-text'

import { useManagedAccounts } from '@/api/accounts'
import { useAuditLog } from '@/api/audit'
import { errorMessage } from '@/api/errors'
import { auditKinds, type AuditEntry, type AuditKind } from '@/api/types'
import { useUsers } from '@/api/users'
import { ChevronDownIcon, ListLogIcon } from '@/components/icons/icons'
import { PageBody, PageHeader } from '@/components/shell/page'
import { Button } from '@/components/ui/button'
import { Chip } from '@/components/ui/chip'
import { Field } from '@/components/ui/field'
import { Select } from '@/components/ui/select'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { Dot } from '@/components/ui/status'
import { Table, TableScroll, Td, Th } from '@/components/ui/table'
import { adminDescription, navLabel } from '@/i18n/labels'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

const kinds = ['all', ...(Object.keys(auditKinds) as AuditKind[])] as const
const ranges: readonly AuditRange[] = ['any', 'day', 'week', 'month']
const everyone = 'everyone'
const allAccounts = 'all'

function isKind(value: string | null): value is AuditKind {
  return value !== null && value in auditKinds
}

function isRange(value: string | null): value is AuditRange {
  return value !== null && (ranges as readonly string[]).includes(value)
}

interface Lookup {
  names: ReadonlyMap<string, string>
  usernames: ReadonlyMap<string, string>
  accounts: ReadonlyMap<string, string>
}

/** Everything the entry recorded, shown on demand. */
function EntryDetails({ entry, lookup, id }: { entry: AuditEntry; lookup: Lookup; id: string }) {
  const { t } = useTranslation()
  const who = actorLabel(t, entry, lookup.names)
  const username = entry.actorUserId ? lookup.usernames.get(entry.actorUserId) : undefined
  const target =
    entry.targetType === 'user' && entry.targetId
      ? (lookup.names.get(entry.targetId) ?? entry.targetId)
      : entry.targetType && entry.targetId
        ? `${entry.targetType} ${entry.targetId}`
        : null
  const rows: { label: string; value: string; mono?: boolean }[] = [
    { label: t('When'), value: exactTime(entry.at) },
    { label: t('Who'), value: username ? `${who} (${username})` : who },
    { label: t('Action'), value: entry.action, mono: true },
  ]
  if (target) rows.push({ label: t('To whom or what'), value: target })
  if (entry.accountId) {
    rows.push({
      label: t('iCloud account'),
      value: lookup.accounts.get(entry.accountId) ?? entry.accountId,
    })
  }
  if (entry.ip) rows.push({ label: t('From the address'), value: entry.ip, mono: true })
  for (const [key, value] of Object.entries(entry.detail)) {
    rows.push({ label: key, value: detailValue(value), mono: true })
  }
  return (
    <dl
      id={id}
      className="m-0 grid grid-cols-[minmax(96px,max-content)_minmax(0,1fr)] gap-x-4 gap-y-1.5 rounded-lg bg-muted px-4 py-3 text-cap"
    >
      {rows.map((row) => (
        <div key={row.label} className="contents">
          <dt className="text-muted-foreground">{row.label}</dt>
          <dd className={cn('m-0 break-words', row.mono && 'mono')}>{row.value}</dd>
        </div>
      ))}
    </dl>
  )
}

function DetailsToggle({
  open,
  onToggle,
  controls,
  label,
}: {
  open: boolean
  onToggle: () => void
  controls: string
  label: string
}) {
  const { t } = useTranslation()
  return (
    <Button
      variant="ghost"
      size="sm"
      aria-expanded={open}
      aria-controls={open ? controls : undefined}
      aria-label={t('Details of “{summary}”', { summary: label })}
      onClick={onToggle}
    >
      {t('Details')}
      <ChevronDownIcon size={16} className={cn(open && 'rotate-180')} />
    </Button>
  )
}

function EntryRow({ entry, lookup }: { entry: AuditEntry; lookup: Lookup }) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  const id = useId()
  const text = entryText(t, entry, lookup.names)
  const account = entry.accountId ? (lookup.accounts.get(entry.accountId) ?? null) : null
  return (
    <>
      <tr className={cn(open && '[&>td]:border-b-0')}>
        <Td className="w-[150px] text-sm whitespace-nowrap text-muted-foreground tabular-nums">
          <time dateTime={entry.at} title={exactTime(entry.at)}>
            {listTime(entry.at)}
          </time>
        </Td>
        <Td>
          <span className="flex items-start gap-2.5">
            <Dot tone={entryTone(entry.action)} className="mt-2" aria-hidden="true" />
            <span className="text-sm">{text}</span>
          </span>
        </Td>
        <Td className="text-sm text-muted-foreground">{account ?? '—'}</Td>
        <Td className="w-[1%] text-right">
          <DetailsToggle
            open={open}
            onToggle={() => setOpen((v) => !v)}
            controls={id}
            label={text}
          />
        </Td>
      </tr>
      {open ? (
        <tr>
          <Td colSpan={4} className="pt-0">
            <EntryDetails entry={entry} lookup={lookup} id={id} />
          </Td>
        </tr>
      ) : null}
    </>
  )
}

function EntryCard({ entry, lookup }: { entry: AuditEntry; lookup: Lookup }) {
  const { t } = useTranslation()
  const [open, setOpen] = useState(false)
  const id = useId()
  const text = entryText(t, entry, lookup.names)
  const account = entry.accountId ? (lookup.accounts.get(entry.accountId) ?? null) : null
  return (
    <li className="flex flex-col gap-2 rounded-xl border border-border bg-card p-4">
      <div className="flex items-start gap-2.5">
        <Dot tone={entryTone(entry.action)} className="mt-2" aria-hidden="true" />
        <div className="flex min-w-0 flex-1 flex-col">
          <p className="text-sm">{text}</p>
          <p className="text-cap text-muted-foreground tabular-nums">
            <time dateTime={entry.at}>{listTime(entry.at)}</time>
            {account ? ` · ${account}` : null}
          </p>
        </div>
      </div>
      <div className="flex justify-end">
        <DetailsToggle open={open} onToggle={() => setOpen((v) => !v)} controls={id} label={text} />
      </div>
      {open ? <EntryDetails entry={entry} lookup={lookup} id={id} /> : null}
    </li>
  )
}

/** Administration › Audit log: sign-ins and changes, newest first, with filters. */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const [params, setParams] = useSearchParams()
  const kindParam = params.get('kind')
  const kind: AuditKind | 'all' = isKind(kindParam) ? kindParam : 'all'
  const rangeParam = params.get('range')
  const range: AuditRange = isRange(rangeParam) ? rangeParam : 'any'
  const actor = params.get('actor') ?? ''
  const account = params.get('account') ?? ''
  const users = useUsers().data?.items ?? []
  const accounts = useManagedAccounts().data?.items ?? []
  const log = useAuditLog(
    {
      ...(kind === 'all' ? {} : { action: auditKinds[kind] }),
      ...(actor ? { actor } : {}),
      ...(account ? { account } : {}),
      limit: 50,
    },
    rangeLength(range),
  )
  const title = navLabel(t, 'audit')
  const filtered = kind !== 'all' || range !== 'any' || !!actor || !!account

  const lookup: Lookup = {
    names: new Map(users.map((u) => [u.id, u.displayName])),
    usernames: new Map(users.map((u) => [u.id, u.username])),
    accounts: new Map(accounts.map((a) => [a.id, a.name])),
  }

  function set(name: string, value: string | null) {
    setParams(
      (current) => {
        const next = new URLSearchParams(current)
        if (value) next.set(name, value)
        else next.delete(name)
        return next
      },
      { replace: true },
    )
  }

  const entries = log.data?.pages.flatMap((page) => page.items) ?? []
  const clear = (
    <Button size="sm" onClick={() => setParams(new URLSearchParams(), { replace: true })}>
      {t('Clear the filters')}
    </Button>
  )

  return (
    <PageBody>
      <PageHeader
        title={title}
        description={adminDescription(t, 'audit')}
        back={{ to: '/admin', label: t('Administration') }}
        bell={desktop}
      />
      <section aria-label={t('Filters')} className="flex flex-col gap-3">
        <div role="group" aria-label={t('Kind of action')} className="flex flex-wrap gap-2">
          {kinds.map((value) => (
            <Chip
              key={value}
              pressed={kind === value}
              className="max-md:h-11"
              onClick={() => set('kind', value === 'all' ? null : value)}
            >
              {kindLabel(t, value)}
            </Chip>
          ))}
        </div>
        <div className="grid grid-cols-[repeat(auto-fit,minmax(min(220px,100%),1fr))] gap-3 md:max-w-[760px]">
          <Field label={t('Who')}>
            <Select
              value={actor || everyone}
              onValueChange={(value) => set('actor', value === everyone ? null : value)}
              options={[
                { value: everyone, label: t('Everyone') },
                ...users.map((u) => ({ value: u.id, label: u.displayName })),
              ]}
            />
          </Field>
          <Field label={t('iCloud account')}>
            <Select
              value={account || allAccounts}
              onValueChange={(value) => set('account', value === allAccounts ? null : value)}
              options={[
                { value: allAccounts, label: t('All iCloud accounts') },
                ...accounts.map((a) => ({ value: a.id, label: a.name })),
              ]}
            />
          </Field>
          <Field label={t('When')}>
            <Select
              value={range}
              onValueChange={(value) => set('range', value === 'any' ? null : value)}
              options={ranges.map((value) => ({ value, label: rangeLabel(t, value) }))}
            />
          </Field>
        </div>
      </section>

      {log.isError ? (
        <ErrorState
          as="h2"
          title={t("The audit log couldn't be loaded")}
          action={
            <Button size="sm" onClick={() => void log.refetch()}>
              {t('Try again')}
            </Button>
          }
        >
          {errorMessage(t, log.error)}
        </ErrorState>
      ) : log.isPending ? (
        <Skeleton className="h-80 rounded-xl" />
      ) : entries.length === 0 ? (
        <EmptyState
          as="h2"
          icon={<ListLogIcon />}
          title={filtered ? t('Nothing matches these filters') : t('Nothing has been logged yet')}
          action={filtered ? clear : undefined}
        >
          {filtered
            ? t('Try another kind of action, person, account or time.')
            : t('Sign-ins and changes to users, access and settings show up here.')}
        </EmptyState>
      ) : (
        <div className="flex flex-col gap-3" aria-busy={log.isPlaceholderData || undefined}>
          {desktop ? (
            <div className="overflow-hidden rounded-xl border border-border bg-card">
              <TableScroll label={t('Entries')} className="relative">
                <Table className="min-w-[640px]">
                  <thead>
                    <tr>
                      <Th>{t('When')}</Th>
                      <Th>{t('What happened')}</Th>
                      <Th>{t('iCloud account')}</Th>
                      <Th>
                        <span className="sr-only">{t('Details')}</span>
                      </Th>
                    </tr>
                  </thead>
                  <tbody>
                    {entries.map((entry) => (
                      <EntryRow key={entry.id} entry={entry} lookup={lookup} />
                    ))}
                  </tbody>
                </Table>
              </TableScroll>
            </div>
          ) : (
            <ol className="flex flex-col gap-2.5">
              {entries.map((entry) => (
                <EntryCard key={entry.id} entry={entry} lookup={lookup} />
              ))}
            </ol>
          )}
          {log.hasNextPage ? (
            <Button
              className="self-center max-md:w-full"
              disabled={log.isFetchingNextPage}
              onClick={() => void log.fetchNextPage()}
            >
              {t('Show older entries')}
            </Button>
          ) : (
            <p className="text-center text-cap text-muted-foreground">
              {t('That is the oldest entry.')}
            </p>
          )}
        </div>
      )}
    </PageBody>
  )
}
