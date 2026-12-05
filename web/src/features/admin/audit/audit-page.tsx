import { useId, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useSearchParams } from 'react-router'

import {
  doerLabel,
  detailValue,
  endReasonText,
  entryText,
  entryTone,
  exactTime,
  isActingMark,
  kindLabel,
  listTime,
  rangeLabel,
  rangeLength,
  type AuditRange,
  type PageKind,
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
import { ActingIcon } from '@/features/acting/acting-icon'
import { formatTime } from '@/lib/format'
import { roleLabel } from '@/i18n/labels'
import { InfoCircleIcon } from '@/components/icons/icons'

// "Signing in as" sits after sign-ins: it is the `acting=true` filter, not a group of actions.
const kinds: readonly (PageKind | 'all')[] = [
  'all',
  'sign_in',
  'acting',
  ...(Object.keys(auditKinds) as AuditKind[]).filter((kind) => kind !== 'sign_in'),
]
const ranges: readonly AuditRange[] = ['any', 'day', 'week', 'month']
const everyone = 'everyone'
const allAccounts = 'all'

function isKind(value: string | null): value is PageKind {
  return value !== null && (value in auditKinds || value === 'acting')
}

function isRange(value: string | null): value is AuditRange {
  return value !== null && (ranges as readonly string[]).includes(value)
}

interface Lookup {
  names: ReadonlyMap<string, string>
  usernames: ReadonlyMap<string, string>
  roles: ReadonlyMap<string, string>
  accounts: ReadonlyMap<string, string>
  /** The entries loaded, to find when a time signed in as someone began and ended. */
  entries: readonly AuditEntry[]
}

/** The time signed in as someone that an entry belongs to: its start and end, where loaded. */
function actingSpan(entry: AuditEntry, entries: readonly AuditEntry[]) {
  const actor = entry.actorUserId
  const person = isActingMark(entry.action) ? entry.targetId : entry.actingAsUserId
  if (!actor || !person) return null
  const at = Date.parse(entry.at)
  const marks = entries.filter((e) => e.actorUserId === actor && e.targetId === person)
  const since = entry.detail.since
  const start =
    entry.action === 'auth.impersonation_end' && typeof since === 'number'
      ? since
      : entry.action === 'auth.impersonation_end' && typeof since === 'string'
        ? Date.parse(since)
        : Math.max(
            ...marks
              .filter((e) => e.action === 'auth.impersonation_start' && Date.parse(e.at) <= at)
              .map((e) => Date.parse(e.at)),
          )
  const ends = marks
    .filter((e) => e.action === 'auth.impersonation_end' && Date.parse(e.at) >= at)
    .map((e) => Date.parse(e.at))
  const end = ends.length > 0 ? Math.min(...ends) : null
  return { start: Number.isFinite(start) ? start : null, end }
}

/** Beside an entry: the start and end of signing in as someone, what was done meanwhile, or a dot. */
function EntryMark({ entry }: { entry: AuditEntry }) {
  if (isActingMark(entry.action)) {
    return (
      <span
        aria-hidden="true"
        className="inline-grid size-6 shrink-0 place-items-center rounded-full bg-foreground text-background"
      >
        <ActingIcon size={14} />
      </span>
    )
  }
  if (entry.actingAsUserId || entry.actingAsName) {
    return (
      <span
        aria-hidden="true"
        className="inline-grid size-6 shrink-0 place-items-center text-muted-foreground"
      >
        <ActingIcon size={16} />
      </span>
    )
  }
  return (
    <span className="inline-grid size-6 shrink-0 place-items-center" aria-hidden="true">
      <Dot tone={entryTone(entry.action)} />
    </span>
  )
}

/** Everything the entry recorded, shown on demand. */
function EntryDetails({ entry, lookup, id }: { entry: AuditEntry; lookup: Lookup; id: string }) {
  const { t, i18n } = useTranslation()
  const who = doerLabel(t, { ...entry, actingAsUserId: null, actingAsName: null }, lookup.names)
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
  ]
  if (entry.actingAsUserId || entry.actingAsName) {
    const id = entry.actingAsUserId
    const name = (id ? lookup.names.get(id) : undefined) ?? entry.actingAsName ?? id ?? ''
    const role = id ? lookup.roles.get(id) : undefined
    rows.push({ label: t('As whom'), value: role ? `${name} (${role})` : name })
  }
  const span =
    entry.actingAsUserId || isActingMark(entry.action) ? actingSpan(entry, lookup.entries) : null
  if (span?.start != null) {
    const start = formatTime(span.start, i18n.language)
    rows.push({
      label: t('This time signed in as'),
      value:
        span.end !== null
          ? t('Began {start}, ended {end}', { start, end: formatTime(span.end, i18n.language) })
          : t('Began {start}', { start }),
    })
  }
  if (entry.action === 'auth.impersonation_end') {
    const end = Date.parse(entry.at)
    const minutes =
      span?.start != null ? Math.max(1, Math.round((end - span.start) / 60_000)) : null
    const how = endReasonText(t, entry.detail.reason, minutes)
    if (how) rows.push({ label: t('How it ended'), value: how })
  }
  rows.push({ label: t('Action'), value: entry.action, mono: true })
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
            <EntryMark entry={entry} />
            <span className="pt-0.5 text-sm">{text}</span>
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
        <EntryMark entry={entry} />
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
  const kind: PageKind | 'all' = isKind(kindParam) ? kindParam : 'all'
  const rangeParam = params.get('range')
  const range: AuditRange = isRange(rangeParam) ? rangeParam : 'any'
  // Who: what they did, and what was done as them (`person`); `actor` is the older address.
  const person = params.get('person') ?? params.get('actor') ?? ''
  const account = params.get('account') ?? ''
  const users = useUsers().data?.items ?? []
  const accounts = useManagedAccounts().data?.items ?? []
  const log = useAuditLog(
    {
      ...(kind === 'all'
        ? {}
        : kind === 'acting'
          ? { acting: true }
          : { action: auditKinds[kind] }),
      ...(person ? { person } : {}),
      ...(account ? { account } : {}),
      limit: 50,
    },
    rangeLength(range),
  )
  const title = navLabel(t, 'audit')
  const filtered = kind !== 'all' || range !== 'any' || !!person || !!account
  const entries = log.data?.pages.flatMap((page) => page.items) ?? []

  const lookup: Lookup = {
    names: new Map(users.map((u) => [u.id, u.displayName])),
    usernames: new Map(users.map((u) => [u.id, u.username])),
    roles: new Map(users.map((u) => [u.id, roleLabel(t, u.role)])),
    accounts: new Map(accounts.map((a) => [a.id, a.name])),
    entries,
  }
  const chosen = users.find((u) => u.id === person)
  const note =
    kind === 'acting'
      ? t('“Signing in as” lists each start and end, and everything done in between.')
      : chosen
        ? chosen.role === 'super_admin'
          ? t('{name}: what they did themself, and what they did signed in as someone else.', {
              name: chosen.displayName,
            })
          : t(
              '{name}: what they did, what was done signed in as them, and when signing in as them began and ended.',
              { name: chosen.displayName },
            )
        : null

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

  const clear = (
    <Button size="sm" onClick={() => setParams(new URLSearchParams(), { replace: true })}>
      {t('Clear the filters')}
    </Button>
  )

  return (
    <PageBody>
      <PageHeader title={title} description={adminDescription(t, 'audit')} />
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
              value={person || everyone}
              onValueChange={(value) => {
                set('actor', null)
                set('person', value === everyone ? null : value)
              }}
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
        {note ? (
          <p className="flex items-start gap-2 text-cap text-muted-foreground">
            <InfoCircleIcon size={16} className="mt-0.5 shrink-0" />
            <span>{note}</span>
          </p>
        ) : null}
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
