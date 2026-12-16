import type { TFunction } from 'i18next'
import { useState, type ReactNode } from 'react'
import { Trans, useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { useCandidates, useDryRun } from '@/api/free-space'
import { errorMessage, fieldMessage } from '@/api/errors'
import type {
  AccountSummary,
  CandidatePage,
  FreeSpaceCandidate,
  FreeSpaceCriteria,
  FreeSpaceLimits,
  FreeSpacePlan,
  FreeSpaceSelection,
} from '@/api/types'
import {
  AlertCircleIcon,
  ClockIcon,
  DownloadIcon,
  FileIcon,
  LivePhotoIcon,
  PhotoIcon,
} from '@/components/icons/icons'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { Sheet, SheetContent, SheetDescription, SheetTitle } from '@/components/ui/sheet'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { joinNames } from '@/i18n/labels'
import { formatBytes, formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

import { CandidateGrid, PreviewStrip } from './candidate-grid'
import { AccountSelect, Conditions } from './conditions'
import {
  blockedTotal,
  chosen,
  conditionLabels,
  formatAgo,
  formatMonth,
  toggle,
  type Excluded,
} from './flow'
import { FlowFrame } from './layout'
import { FreeSpaceHealth } from '@/features/backup-health/free-space-health'
import { paths } from '@/app/paths'

/** What the later steps confirm: the selection and its totals. */
export interface Confirmation {
  selection: FreeSpaceSelection
  count: number
  bytes: number
  takenFrom: string | null
  takenTo: string | null
}

export interface ChooseStepProps {
  accounts: readonly AccountSummary[]
  accountId: string
  onAccountChange: (id: string) => void
  criteria: FreeSpaceCriteria
  onCriteriaChange: (criteria: FreeSpaceCriteria) => void
  excluded: Excluded
  onExcludedChange: (excluded: Excluded) => void
  limits: FreeSpaceLimits
  cancel: ReactNode
  /** Phone: where the back button leads. */
  backTo: string
  onNext: (confirmation: Confirmation) => void
}

/** Step 1: the account, the conditions, the candidates (all chosen; a press leaves one out). */
export function ChooseStep(props: ChooseStepProps) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const { accountId, criteria, excluded, limits } = props
  const candidates = useCandidates(accountId, criteria)
  const dryRun = useDryRun(accountId)
  const [planOpen, setPlanOpen] = useState(false)
  const first = candidates.data?.pages[0]
  const items = candidates.data?.pages.flatMap((page) => page.items) ?? []
  const totals = first ? chosen(first.matching, excluded) : null
  const tooMany = totals !== null && totals.count > limits.maxPerRun
  const nothing = totals !== null && totals.count === 0
  const selection: FreeSpaceSelection = { criteria, exclude: Object.keys(excluded) }
  const rangeError = fieldMessage(t, candidates.error, 'to')
  const account = props.accounts.find((a) => a.id === accountId)
  const health = first?.health ?? account?.backupHealth
  const healthRow = (phone: boolean) =>
    health && account ? (
      <FreeSpaceHealth
        health={health}
        accountId={account.id}
        accountName={account.name}
        phone={phone}
      />
    ) : null

  const next = () => {
    if (!first || !totals || nothing || tooMany) return
    props.onNext({
      selection,
      count: totals.count,
      bytes: totals.bytes,
      takenFrom: first.matching.takenFrom,
      takenTo: first.matching.takenTo,
    })
  }
  const runDry = () => {
    setPlanOpen(true)
    dryRun.mutate(selection)
  }
  const blockReason = nothing
    ? t('Choose at least one photo.')
    : tooMany
      ? t('At most {max} photos can be moved in one run. Narrow the conditions.', {
          max: formatNumber(limits.maxPerRun),
        })
      : null

  const toggleItem = (item: FreeSpaceCandidate) =>
    props.onExcludedChange(toggle(excluded, item.id, item.bytes))
  const title = t('Choose the photos to take out of iCloud')
  const lead = t(
    'Only photos that are safely backed up are listed. They stay in the vault; in iCloud they go to Recently Deleted, which iCloud clears after 30 days.',
  )
  const dialog = (
    <DryRunDialog
      open={planOpen}
      onOpenChange={setPlanOpen}
      plan={dryRun.data}
      error={dryRun.error}
      pending={dryRun.isPending}
      batchSize={limits.batchSize}
    />
  )
  const conditions = (
    <Conditions
      criteria={criteria}
      onChange={props.onCriteriaChange}
      leftOut={first?.leftOut}
      sharedLibrary={limits.sharedLibrary}
      largeBytes={limits.largeBytes}
      rangeError={rangeError}
    />
  )
  const failed =
    candidates.isError && !rangeError ? (
      <ErrorState title={t("Couldn't list the photos")}>
        {errorMessage(t, candidates.error)}
      </ErrorState>
    ) : null

  if (!desktop) {
    return (
      <PhoneChoose
        {...props}
        title={title}
        first={first}
        items={items}
        totals={totals}
        conditions={conditions}
        loading={candidates.isPending}
        failed={failed}
        hasMore={candidates.hasNextPage}
        loadingMore={candidates.isFetchingNextPage}
        onMore={() => void candidates.fetchNextPage()}
        onToggle={toggleItem}
        blockReason={blockReason}
        onNextStep={next}
        onDryRun={runDry}
        dialog={dialog}
        health={healthRow(true)}
      />
    )
  }

  return (
    <FlowFrame title={title} step={0} headerEnd={props.cancel}>
      <div className="flex flex-wrap items-end gap-x-8 gap-y-4">
        <div className="flex flex-[1_1_460px] flex-col gap-1.5">
          <h1 className="text-xl">{title}</h1>
          <p className="max-w-[640px] text-sm text-muted-foreground">{lead}</p>
        </div>
        <Totals totals={totals} />
      </div>
      {healthRow(false)}
      <div className="flex flex-wrap items-start gap-6">
        <Card className="flex min-w-0 flex-[1_1_300px] flex-col gap-5 p-5">
          <AccountSelect
            accounts={props.accounts}
            value={accountId}
            onChange={props.onAccountChange}
          />
          {conditions}
        </Card>
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
          {failed ?? (
            <section
              aria-labelledby="fs-candidates"
              className="flex flex-col gap-3.5 rounded-xl border border-border bg-card px-5 py-[18px]"
            >
              <div className="flex flex-wrap items-center gap-x-3.5 gap-y-2">
                <h2 id="fs-candidates" className="flex-[1_1_auto] text-md tabular-nums">
                  {first && totals
                    ? t('{matching} match, {selected} selected', {
                        matching: formatNumber(first.matching.count),
                        selected: formatNumber(totals.count),
                      })
                    : t('Photos that can be chosen')}
                </h2>
                {items.length > 0 ? (
                  <span className="text-cap text-muted-foreground">
                    {t('Click one to leave it out')}
                  </span>
                ) : null}
                {totals && totals.left > 0 ? (
                  <Button variant="ghost" size="sm" onClick={() => props.onExcludedChange({})}>
                    {t('Select all')}
                  </Button>
                ) : null}
              </div>
              <CandidateList
                first={first}
                items={items}
                excluded={excluded}
                loading={candidates.isPending}
                onToggle={toggleItem}
                hasMore={candidates.hasNextPage}
                loadingMore={candidates.isFetchingNextPage}
                onMore={() => void candidates.fetchNextPage()}
              />
            </section>
          )}
          {first ? (
            <Blocked
              blocked={first.blocked}
              accountId={accountId}
              unsupportedKinds={limits.unsupportedKinds}
            />
          ) : null}
        </div>
      </div>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-3 rounded-xl border border-border bg-card px-5 py-3.5 shadow-e2">
        <div className="flex flex-[1_1_360px] flex-col">
          <p className="text-sm tabular-nums">{totals ? <ChosenLine totals={totals} /> : ' '}</p>
          {blockReason ? (
            <p id="fs-next-reason" className="text-cap text-st-err">
              {blockReason}
            </p>
          ) : null}
        </div>
        <Button variant="ghost" onClick={runDry} disabled={!totals || nothing || tooMany}>
          {t('Dry run first, only list them')}
        </Button>
        <Button
          variant="primary"
          size="lg"
          onClick={next}
          disabled={!totals || nothing || tooMany}
          aria-describedby={blockReason ? 'fs-next-reason' : undefined}
        >
          {t('Next: see what will happen')}
        </Button>
      </div>
      {dialog}
    </FlowFrame>
  )
}

/** "38.3 GB can be freed, 2,148 photos" at the top right. */
function Totals({ totals }: { totals: { count: number; bytes: number } | null }) {
  const { t } = useTranslation()
  return (
    <div className="flex items-baseline gap-3.5">
      <p className="text-[44px] leading-[48px] font-semibold text-primary tabular-nums">
        {totals ? formatBytes(totals.bytes) : '—'}
      </p>
      <p className="text-sm text-muted-foreground tabular-nums">
        {t('Can free')}
        <br />
        {totals
          ? t('{n} photos', {
              count: totals.count,
              n: formatNumber(totals.count),
              defaultValue_one: '{n} photo',
            })
          : ' '}
      </p>
    </div>
  )
}

function ChosenLine({ totals }: { totals: { count: number; bytes: number; left: number } }) {
  const values = {
    selected: formatNumber(totals.count),
    size: formatBytes(totals.bytes),
    left: formatNumber(totals.left),
  }
  const components = {
    strong: <span className="font-semibold" />,
    muted: <span className="text-muted-foreground" />,
  }
  return totals.left > 0 ? (
    <Trans
      i18nKey="<strong>{selected} selected, can free {size}</strong><muted> (you left out {left})</muted>"
      values={values}
      components={components}
    />
  ) : (
    <Trans
      i18nKey="<strong>{selected} selected, can free {size}</strong>"
      values={values}
      components={components}
    />
  )
}

function CandidateList({
  first,
  items,
  excluded,
  loading,
  onToggle,
  hasMore,
  loadingMore,
  onMore,
  className,
}: {
  first: CandidatePage | undefined
  items: readonly FreeSpaceCandidate[]
  excluded: Excluded
  loading: boolean
  onToggle: (item: FreeSpaceCandidate) => void
  hasMore: boolean
  loadingMore: boolean
  onMore: () => void
  className?: string
}) {
  const { t } = useTranslation()
  if (loading || !first) {
    return (
      <div className="grid grid-cols-[repeat(auto-fill,minmax(min(96px,100%),1fr))] gap-1">
        {Array.from({ length: 16 }, (_, i) => (
          <Skeleton key={i} className="aspect-square rounded-photo" />
        ))}
      </div>
    )
  }
  if (items.length === 0) {
    return (
      <EmptyState icon={<PhotoIcon />} title={t('No photos match these conditions')}>
        {t('Try an earlier date, or include more kinds of photos.')}
      </EmptyState>
    )
  }
  return (
    <div className={cn('flex flex-col gap-3', className)}>
      <CandidateGrid
        items={items}
        excluded={excluded}
        onToggle={onToggle}
        label={t('Photos to take out of iCloud')}
      />
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <p className="flex-1 text-cap text-muted-foreground tabular-nums">
          {first.matching.takenFrom && first.matching.takenTo
            ? t('Showing the oldest {shown} of those taken {from} to {to}.', {
                shown: formatNumber(items.length),
                from: formatMonth(first.matching.takenFrom),
                to: formatMonth(first.matching.takenTo),
              })
            : null}
        </p>
        {hasMore ? (
          <Button variant="secondary" size="sm" onClick={onMore} disabled={loadingMore}>
            {t('Show more')}
          </Button>
        ) : null}
      </div>
    </div>
  )
}

/** The kinds not offered yet, in words ("Live Photos, RAW + JPEG pairs and bursts"). */
function unsupportedNames(t: TFunction, kinds: readonly string[], language: string): string {
  const names = kinds.map((kind) =>
    kind === 'live_photo'
      ? t('Live Photos')
      : kind === 'raw'
        ? t('RAW + JPEG pairs')
        : kind === 'burst'
          ? t('Bursts')
          : kind,
  )
  return joinNames(language, names)
}

/** What matches but cannot be chosen, and why: kinds not offered yet, or not safely backed up. */
function Blocked({
  blocked,
  accountId,
  unsupportedKinds,
}: {
  blocked: CandidatePage['blocked']
  accountId: string
  unsupportedKinds: readonly string[]
}) {
  const { t, i18n } = useTranslation()
  const [now] = useState(() => Date.now())
  const total = blockedTotal(blocked)
  if (total === 0) return null
  const n = (count: number) => formatNumber(count)
  return (
    <section
      aria-labelledby="fs-blocked"
      className="flex flex-col rounded-xl border border-border bg-card py-2"
    >
      <div className="flex flex-wrap items-baseline gap-x-2.5 gap-y-1 px-5 pt-2.5 pb-1.5">
        <h2 id="fs-blocked" className="flex-[1_1_auto] text-md tabular-nums">
          {t("{n} can't be chosen", { n: n(total) })}
        </h2>
        <span className="text-cap text-muted-foreground">
          {t('Only photos confirmed as backed up, of kinds that can be moved, leave iCloud')}
        </span>
      </div>
      <ul className="m-0 flex list-none flex-col p-0">
        {blocked.unsupported > 0 ? (
          <BlockedRow
            icon={<LivePhotoIcon className="text-muted-foreground" />}
            title={t('{kinds}, {n}', {
              kinds: unsupportedNames(t, unsupportedKinds, i18n.language),
              n: n(blocked.unsupported),
            })}
            detail={t(
              "Not offered yet: what moving them to Recently Deleted does in iCloud hasn't been seen. They stay in iCloud, and the vault keeps them.",
            )}
          />
        ) : null}
        {blocked.notKept > 0 ? (
          <BlockedRow
            icon={<FileIcon className="text-muted-foreground" />}
            title={t('Originals not kept, {n}', { n: n(blocked.notKept) })}
            detail={t(
              "This account's versions leave out originals, so the vault has no original of them to keep.",
            )}
            action={
              <Button variant="ghost" size="sm" asChild>
                <Link to={paths.account(accountId, 'photos')}>{t('Versions')}</Link>
              </Button>
            }
          />
        ) : null}
        {blocked.notDownloaded > 0 ? (
          <BlockedRow
            icon={<DownloadIcon className="text-muted-foreground" />}
            title={t('Not downloaded yet, {n}', { n: n(blocked.notDownloaded) })}
            detail={t(
              'The next sync downloads them; once downloaded and verified they can be chosen.',
            )}
          />
        ) : null}
        {blocked.verifyFailed > 0 ? (
          <BlockedRow
            icon={<AlertCircleIcon className="text-st-err" />}
            title={t('Verification failed, {n}', { n: n(blocked.verifyFailed) })}
            detail={t(
              "The files in the vault differ from iCloud's; they will be downloaded again.",
            )}
            action={
              <Button variant="ghost" size="sm" asChild>
                <Link to={paths.account(accountId)}>{t('See which')}</Link>
              </Button>
            }
          />
        ) : null}
        {blocked.notRechecked > 0 ? (
          <BlockedRow
            icon={<ClockIcon className="text-muted-foreground" />}
            title={t('Not checked again for too long, {n}', { n: n(blocked.notRechecked) })}
            detail={
              blocked.oldestCheckAt
                ? t(
                    'The files were last confirmed to be there and match {ago}; the next sync checks them again.',
                    { ago: formatAgo(blocked.oldestCheckAt, now) },
                  )
                : t('The next sync checks them again.')
            }
          />
        ) : null}
      </ul>
    </section>
  )
}

function BlockedRow({
  icon,
  title,
  detail,
  action,
}: {
  icon: ReactNode
  title: string
  detail: string
  action?: ReactNode
}) {
  return (
    <li className="flex items-center gap-3.5 border-t border-border px-5 py-2.5">
      <span className="flex-none [&>svg]:size-5">{icon}</span>
      <div className="min-w-0 flex-1">
        <p className="text-sm font-semibold tabular-nums">{title}</p>
        <p className="text-cap text-muted-foreground">{detail}</p>
      </div>
      {action}
    </li>
  )
}

/** The dry run's answer: what a run would move, by year; nothing moved. */
function DryRunDialog({
  open,
  onOpenChange,
  plan,
  error,
  pending,
  batchSize,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  plan: FreeSpacePlan | undefined
  error: unknown
  pending: boolean
  batchSize: number
}) {
  const { t } = useTranslation()
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={onOpenChange}
      title={t('Dry run: nothing was moved')}
      description={
        plan && !pending
          ? t(
              'A run would move {count} photos to Recently Deleted in {batches} batches of {size}, about {bytes} in all.',
              {
                count: formatNumber(plan.count),
                batches: formatNumber(plan.batches),
                size: formatNumber(batchSize),
                bytes: formatBytes(plan.bytes),
              },
            )
          : undefined
      }
      footer={
        <Button variant="secondary" onClick={() => onOpenChange(false)}>
          {t('Done')}
        </Button>
      }
    >
      {pending ? (
        <Skeleton className="h-32" />
      ) : error ? (
        <p role="alert" className="text-sm text-st-err">
          {errorMessage(t, error)}
        </p>
      ) : plan ? (
        <ul
          aria-label={t('By year')}
          className="m-0 flex list-none flex-col rounded-xl border border-border p-0"
        >
          {plan.byYear.map((row) => (
            <li
              key={row.year ?? 'none'}
              className="flex items-baseline gap-3 px-4 py-2.5 text-sm tabular-nums [&+&]:border-t [&+&]:border-border"
            >
              <span className="flex-1 font-semibold">
                {row.year === null ? t('No date') : String(row.year)}
              </span>
              <span>
                {t('{n} photos', {
                  count: row.count,
                  n: formatNumber(row.count),
                  defaultValue_one: '{n} photo',
                })}
              </span>
              <span className="w-[72px] text-right text-muted-foreground">
                {formatBytes(row.bytes)}
              </span>
            </li>
          ))}
        </ul>
      ) : null}
    </ResponsiveDialog>
  )
}

/** Step 1 on a phone: the space that can be freed, the conditions as labels, a preview. */
function PhoneChoose({
  accounts,
  accountId,
  onAccountChange,
  criteria,
  excluded,
  onExcludedChange,
  backTo,
  title,
  first,
  items,
  totals,
  conditions,
  loading,
  failed,
  hasMore,
  loadingMore,
  onMore,
  onToggle,
  blockReason,
  onNextStep,
  onDryRun,
  dialog,
  limits,
  health,
}: ChooseStepProps & {
  title: string
  first: CandidatePage | undefined
  items: readonly FreeSpaceCandidate[]
  totals: { count: number; bytes: number; left: number } | null
  conditions: ReactNode
  loading: boolean
  failed: ReactNode
  hasMore: boolean
  loadingMore: boolean
  onMore: () => void
  onToggle: (item: FreeSpaceCandidate) => void
  blockReason: string | null
  onNextStep: () => void
  onDryRun: () => void
  dialog: ReactNode
  /** The account's backup health, right under its menu. */
  health: ReactNode
}) {
  const { t } = useTranslation()
  const [sheet, setSheet] = useState<'conditions' | 'all' | null>(null)
  const blocked = first ? blockedTotal(first.blocked) : 0
  const labels = conditionLabels(t, criteria, limits.largeBytes)
  return (
    <FlowFrame
      title={title}
      step={0}
      back={{ label: t('Back'), to: backTo }}
      phoneFooter={
        <>
          <p className="text-center text-cap text-muted-foreground">
            {t('Photos stay in the vault; in iCloud they go to Recently Deleted.')}
          </p>
          {blockReason ? (
            <p id="fs-next-reason" className="text-center text-cap text-st-err">
              {blockReason}
            </p>
          ) : null}
          <Button
            variant="primary"
            size="lg"
            block
            onClick={onNextStep}
            disabled={!totals || blockReason !== null}
            aria-describedby={blockReason ? 'fs-next-reason' : undefined}
          >
            {t('Next: see what will happen')}
          </Button>
        </>
      }
    >
      <h1 className="sr-only">{title}</h1>
      <div className="flex flex-col gap-2">
        <AccountSelect
          accounts={accounts}
          value={accountId}
          onChange={onAccountChange}
          hint={false}
          hideLabel
        />
        {health}
      </div>
      {failed ?? (
        <>
          <div className="flex flex-col gap-0.5 px-1">
            <p className="text-cap text-muted-foreground">{t('Can free')}</p>
            <p className="text-[44px] leading-[50px] font-semibold text-primary tabular-nums">
              {totals ? formatBytes(totals.bytes) : '—'}
            </p>
            <p className="text-sm tabular-nums">
              {totals && first?.matching.takenFrom && first.matching.takenTo
                ? t('{n} photos, taken {from} to {to}', {
                    n: formatNumber(totals.count),
                    from: formatMonth(first.matching.takenFrom),
                    to: formatMonth(first.matching.takenTo),
                  })
                : totals
                  ? t('{n} photos', {
                      count: totals.count,
                      n: formatNumber(totals.count),
                      defaultValue_one: '{n} photo',
                    })
                  : ' '}
            </p>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            {labels.map((label) => (
              <Badge key={label} className="h-7">
                {label}
              </Badge>
            ))}
            <Button
              variant="ghost"
              size="sm"
              className="text-primary"
              onClick={() => setSheet('conditions')}
            >
              {t('Change conditions')}
            </Button>
          </div>
          {loading ? (
            <Skeleton className="aspect-[2/1] rounded-[10px]" />
          ) : items.length > 0 ? (
            <>
              <PreviewStrip items={items} />
              <Button
                variant="link"
                className="self-start text-sm font-normal tabular-nums underline"
                onClick={() => setSheet('all')}
              >
                {t('See all {n}, leave out any one by one', {
                  n: formatNumber(first?.matching.count ?? 0),
                })}
              </Button>
            </>
          ) : (
            <EmptyState icon={<PhotoIcon />} title={t('No photos match these conditions')}>
              {t('Try an earlier date, or include more kinds of photos.')}
            </EmptyState>
          )}
          {/* What can't be chosen and why, as on desktops (kinds not offered yet, not backed up). */}
          {first && blocked > 0 ? (
            <Blocked
              blocked={first.blocked}
              accountId={accountId}
              unsupportedKinds={limits.unsupportedKinds}
            />
          ) : null}
          {totals && totals.count > 0 ? (
            <Button variant="secondary" className="self-start max-md:h-11" onClick={onDryRun}>
              {t('Dry run first, only list them')}
            </Button>
          ) : null}
        </>
      )}
      <Sheet
        open={sheet === 'conditions'}
        onOpenChange={(open) => setSheet(open ? 'conditions' : null)}
      >
        <SheetContent aria-describedby={undefined}>
          <div className="flex flex-col gap-5 px-5 pt-4 pb-2">
            <SheetTitle className="text-lg">{t('Conditions')}</SheetTitle>
            {conditions}
            <Button variant="primary" size="lg" block onClick={() => setSheet(null)}>
              {t('Done')}
            </Button>
          </div>
        </SheetContent>
      </Sheet>
      <Sheet open={sheet === 'all'} onOpenChange={(open) => setSheet(open ? 'all' : null)}>
        <SheetContent className="h-[92dvh]">
          <div className="flex flex-col gap-1 px-4 pt-3 pb-2">
            <SheetTitle className="text-lg tabular-nums">
              {first && totals
                ? t('{matching} match, {selected} selected', {
                    matching: formatNumber(first.matching.count),
                    selected: formatNumber(totals.count),
                  })
                : t('Photos that can be chosen')}
            </SheetTitle>
            <SheetDescription className="text-cap text-muted-foreground">
              {t('Tap one to leave it out.')}
            </SheetDescription>
          </div>
          <div className="flex flex-1 flex-col gap-3 px-4 pb-2">
            <CandidateList
              first={first}
              items={items}
              excluded={excluded}
              loading={loading}
              onToggle={onToggle}
              hasMore={hasMore}
              loadingMore={loadingMore}
              onMore={onMore}
            />
          </div>
          <div className="sticky bottom-0 flex flex-col gap-2 bg-popover px-4 pt-2">
            {totals && totals.left > 0 ? (
              <Button variant="ghost" block className="h-11" onClick={() => onExcludedChange({})}>
                {t('Select all')}
              </Button>
            ) : null}
            <Button variant="primary" size="lg" block onClick={() => setSheet(null)}>
              {t('Done')}
            </Button>
          </div>
        </SheetContent>
      </Sheet>
      {dialog}
    </FlowFrame>
  )
}
