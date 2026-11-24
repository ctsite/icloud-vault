import { useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { useBuckets } from '@/api/library'
import { useAccounts, useCurrentUser } from '@/api/queries'
import {
  CheckCircleIcon,
  GridLargeIcon,
  GridMediumIcon,
  GridSmallIcon,
  IdCardIcon,
  SyncIcon,
} from '@/components/icons/icons'
import {
  AccountFilterButton,
  AccountFilterChips,
  useAccountFilter,
} from '@/components/shell/account-filter'
import { PageHeader, TopBar } from '@/components/shell/page'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Progress } from '@/components/ui/progress'
import { SegmentedControl } from '@/components/ui/segmented'
import { EmptyState, Skeleton } from '@/components/ui/states'
import { savedSize, saveSize } from '@/features/library/grid/memory'
import { useGridSelection } from '@/features/library/grid/selection'
import { PhotoGrid, type GridSize } from '@/features/library/photo-grid'
import { LibraryActions, SelectionBar } from '@/features/library/selection-bar'
import { formatNumber } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'

import { chosenAccount, filterAccounts, timelineSource } from './timeline-filter'

/**
 * Photos: the timeline of every iCloud account the user sees (their own,
 * those shared with them, every one for the super administrator), merged,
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

  const intro = (
    <div className="flex flex-col gap-4 pb-6 max-md:px-3 max-md:pb-3 md:gap-4">
      {/* On phones the selection bar covers the heading (it stays, so nothing moves). */}
      <PageHeader
        title={t('Photos')}
        bell={false}
        className={desktop ? undefined : 'px-1'}
        description={
          desktop && accounts.length > 0 && total !== undefined
            ? t('{n} iCloud accounts, {items} items', {
                defaultValue_one: '{n} iCloud account, {items} items',
                count: shown,
                n: formatNumber(shown),
                items: formatNumber(total),
              })
            : undefined
        }
        actions={
          desktop ? undefined : (
            <>
              <AccountFilterButton />
              {selectButton}
            </>
          )
        }
      />
      {desktop ? <AccountFilterChips /> : null}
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

  const empty =
    accountList.isSuccess && accounts.length === 0 ? (
      <EmptyState
        as="h2"
        icon={<IdCardIcon />}
        title={t('No iCloud account linked yet')}
        className="py-12 max-md:mx-3"
        action={
          <Button asChild size="sm" variant="primary">
            <Link to="/link">{t('Link an iCloud account')}</Link>
          </Button>
        }
      >
        {t('Once linked, photos start syncing to this host.')}
      </EmptyState>
    ) : (
      <EmptyState
        as="h2"
        icon={<SyncIcon />}
        title={t('Nothing synced yet')}
        className="py-12 max-md:mx-3"
      >
        {t('Photos appear here as soon as the first sync brings them in.')}
      </EmptyState>
    )

  return (
    <>
      {desktop ? (
        selection.active ? (
          <SelectionBar selection={selection} actions={<LibraryActions selection={selection} />} />
        ) : (
          <TopBar>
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
            {selectButton}
          </TopBar>
        )
      ) : selection.active ? (
        <SelectionBar selection={selection} actions={<LibraryActions selection={selection} />} />
      ) : null}
      <div
        className={
          desktop ? 'pt-6 pr-4 pb-14 pl-8' : selection.active ? 'pt-3 pb-[132px]' : 'pt-3 pb-4'
        }
      >
        {accountList.isPending ? (
          <Skeleton className="h-64 rounded-xl" />
        ) : (
          <PhotoGrid
            source={source}
            label={t('Photos')}
            selection={selection}
            size={size}
            onSizeChange={setSize}
            top={intro}
            empty={empty}
          />
        )}
      </div>
    </>
  )
}
