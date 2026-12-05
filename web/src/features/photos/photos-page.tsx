import { useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, useSearchParams } from 'react-router'

import { useBuckets } from '@/api/library'
import { useAccounts, useCurrentUser } from '@/api/queries'
import {
  CheckCircleIcon,
  GridLargeIcon,
  GridMediumIcon,
  GridSmallIcon,
} from '@/components/icons/icons'
import {
  AccountFilterButton,
  AccountFilterChips,
  useAccountFilter,
} from '@/components/shell/account-filter'
import { PhoneTopLeft } from '@/components/shell/library-shell'
import { PageHeader } from '@/components/shell/page'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Progress } from '@/components/ui/progress'
import { BootSheet } from '@/components/shell/boot-frame'
import { SegmentedControl } from '@/components/ui/segmented'
import { savedSize, saveSize } from '@/features/library/grid/memory'
import { useGridSelection } from '@/features/library/grid/selection'
import { phoneColumns, rowTargets } from '@/features/library/grid/model'
import { PhotoGrid, type GridSize } from '@/features/library/photo-grid'
import { LibraryActions, SelectionBar } from '@/features/library/selection-bar'
import { formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'

import { LibraryEmpty } from './library-empty'
import { chosenAccount, filterAccounts, timelineSource } from './timeline-filter'

/**
 * Photos: the timeline of every iCloud account the user sees (their own and
 * those shared with them, the super administrator too), merged,
 * with a filter by account when there is more than one. Notices for the
 * user's accounts (sign in again, a first sync) sit above the photos.
 */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const user = useCurrentUser()
  const accountList = useAccounts()
  const accounts = useMemo(() => filterAccounts(accountList.data?.items ?? []), [accountList.data])
  const [filter] = useAccountFilter()
  // An address naming an account waits for the accounts to check it; without one, nothing waits.
  const [params] = useSearchParams()
  const checking = params.has('account') && accountList.isPending
  // An address naming an account the user doesn't see shows them all.
  const chosen = chosenAccount(accounts, filter)
  const chosenId = chosen?.id
  const source = useMemo(() => timelineSource(chosenId), [chosenId])
  const selection = useGridSelection()
  const [size, setSize] = useState<GridSize>(savedSize)
  const chooseSize = (next: GridSize) => {
    saveSize(next)
    setSize(next)
  }
  const buckets = useBuckets(source, 'day')
  const total = buckets.data?.total
  const shown = chosen ? 1 : accounts.length

  // Another account's photos: start choosing again, from the top.
  const [selectionFor, setSelectionFor] = useState(chosenId)
  if (selectionFor !== chosenId) {
    setSelectionFor(chosenId)
    selection.exit()
  }
  const shownFor = useRef(chosenId)
  useEffect(() => {
    if (shownFor.current === chosenId) return
    shownFor.current = chosenId
    window.scrollTo({ top: 0 })
  }, [chosenId])

  const firstSync = accounts.filter((a) => a.status === 'syncing' && !a.lastSuccessAt)
  const needsReauth = accounts.filter((a) => a.status === 'needs_reauth' && a.owner?.id === user.id)

  const selectButton = (
    <Button
      variant={desktop ? 'secondary' : 'ghost'}
      className={desktop ? undefined : 'h-11 px-2.5'}
      onClick={selection.start}
      disabled={!total}
    >
      {desktop ? <CheckCircleIcon /> : null}
      {t('Select')}
    </Button>
  )

  const sizes = (
    <SegmentedControl<GridSize>
      aria-label={t('Tile size')}
      value={size}
      onValueChange={chooseSize}
      options={[
        { value: 'small', label: <GridSmallIcon size={16} />, ariaLabel: t('Small tiles') },
        {
          value: 'medium',
          label: <GridMediumIcon size={16} />,
          ariaLabel: t('Medium tiles'),
        },
        { value: 'large', label: <GridLargeIcon size={16} />, ariaLabel: t('Large tiles') },
      ]}
    />
  )

  const intro = (
    <div className="flex flex-col gap-3 pb-1 max-md:px-3 max-md:pb-1">
      {/*
        The months are the large headings; the page's title is for screen
        readers. Its summary stays in the title's description.
      */}
      <PageHeader
        title={t('Photos')}
        className="sr-only"
        description={
          accounts.length > 0 && total !== undefined
            ? t('{n} iCloud accounts, {items} items', {
                defaultValue_one: '{n} iCloud account, {items} items',
                count: shown,
                n: formatNumber(shown),
                items: formatNumber(total),
              })
            : undefined
        }
      />
      {desktop ? (
        <div className="flex flex-wrap items-center gap-2">
          <AccountFilterChips />
          <div className="ml-auto flex items-center gap-2">
            {sizes}
            {selection.active ? null : selectButton}
          </div>
        </div>
      ) : (
        <PhoneTopLeft>
          <AccountFilterButton />
          <span className="flex-1" />
          {selection.active ? null : selectButton}
        </PhoneTopLeft>
      )}
      {needsReauth.map((account) => (
        <Alert key={account.id} tone="warn" className="flex-wrap">
          <div className="min-w-0 flex-[1_1_200px]">
            <p className="font-semibold">
              {t('{account} needs sign-in', { account: account.name })}
            </p>
            <p className="text-cap text-muted-foreground">
              {t(
                'Syncing is paused. It resumes once you sign in again; photos already backed up are safe.',
              )}
            </p>
          </div>
          {/* On phones the button wraps under the text and lines up with it. */}
          <Button variant="primary" asChild className="h-11 max-md:ml-8 md:h-10">
            <Link to={`/accounts/${encodeURIComponent(account.id)}/verify`}>
              {t('Sign in again')}
            </Link>
          </Button>
        </Alert>
      ))}
      {firstSync.map((account) => {
        const run = account.sync
        const done = run?.done ?? 0
        const all = run?.total ?? null
        return (
          <Alert key={account.id} tone="sync" className="flex-wrap items-center">
            <p className="flex-[1_1_300px]">
              {t(
                '{account} is running its first sync. Photos will appear on the timeline as they arrive.',
                { account: account.name },
              )}
            </p>
            {all ? (
              <div className="flex flex-[0_1_280px] items-center gap-2.5">
                <Progress
                  tone="sync"
                  className="flex-1"
                  value={(done / all) * 100}
                  label={t('First sync progress')}
                  valueText={`${formatNumber(done)} / ${formatNumber(all)}`}
                />
                <span className="text-cap text-muted-foreground tabular-nums">
                  {formatNumber(done)} / {formatNumber(all)}
                </span>
              </div>
            ) : null}
          </Alert>
        )
      })}
    </div>
  )

  // The grid's own placeholders, while the accounts it depends on load.
  const placeholders = (
    <div className="relative h-[calc(100dvh-var(--acting-bar))]">
      <BootSheet
        month
        day
        row={rowTargets[size]}
        columns={phoneColumns[size]}
        className="absolute inset-y-0 left-0 right-0 md:right-[88px]"
      />
    </div>
  )

  // Which empty state is known only once the accounts are.
  const empty = accountList.isPending ? (
    placeholders
  ) : (
    <LibraryEmpty
      noAccounts={accountList.isSuccess && accounts.length === 0}
      className="max-md:mx-3"
    />
  )

  return (
    <>
      {selection.active ? (
        <SelectionBar selection={selection} actions={<LibraryActions selection={selection} />} />
      ) : null}
      <div
        className={desktop ? 'px-5 pt-1 pb-28' : selection.active ? 'pt-0 pb-[132px]' : 'pt-0 pb-4'}
      >
        {checking ? (
          <>
            {intro}
            {placeholders}
          </>
        ) : (
          <PhotoGrid
            source={source}
            label={t('Photos')}
            selection={selection}
            size={size}
            onSizeChange={setSize}
            top={intro}
            empty={empty}
            monthHeadings
          />
        )}
      </div>
    </>
  )
}
