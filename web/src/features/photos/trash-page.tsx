/**
 * The vault's trash: what people removed from the vault, by the day it was
 * removed, saying who removed it and from which iCloud account; each photo
 * says how many days it has left before it is deleted from the NAS. Chosen
 * items can be restored or cleared now; the header empties the trash. Only
 * the vault is affected, never iCloud.
 */
import { useQuery } from '@tanstack/react-query'
import { useEffect, useId, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { errorMessage } from '@/api/errors'
import { libraryApi, libraryKeys, useBuckets } from '@/api/library'
import { useAccounts, useCurrentUser } from '@/api/queries'
import { canRemove, useEmptyTrash, useTrashDays } from '@/api/trash'
import type { AssetSummary } from '@/api/types'
import { TrashIcon } from '@/components/icons/icons'
import { PageBody } from '@/components/shell/page'
import { Button } from '@/components/ui/button'
import { ConfirmDialog } from '@/components/ui/dialog'
import { ErrorState } from '@/components/ui/states'
import { toast } from '@/components/ui/toast'
import { listSource } from '@/features/library/list-source'
import { PhotoGrid } from '@/features/library/photo-grid'
import { formatNumber } from '@/lib/format'

import { focusHeading, useListAccount, usePageSelection } from './trash/hooks'
import { DayHeading, EmptyBox, FilterNote, PageIntro, Reason } from './trash/parts'
import { TrashBar } from './trash/trash-bar'
import {
  daysLeft,
  daysLeftLabel,
  purgeTime,
  removedByLine,
  removedHeading,
} from './trash/trash-text'

export function Component() {
  const { t, i18n } = useTranslation()
  const user = useCurrentUser()
  const accounts = useAccounts().data?.items
  const trashDays = useTrashDays()
  const { accountId, name: accountName, showAll } = useListAccount()
  const selection = usePageSelection()
  const days = formatNumber(trashDays)
  const title = t('Trash')

  const source = useMemo(
    () => listSource({ area: 'trash', order: 'removed', accounts: accountId ? [accountId] : [] }),
    [accountId],
  )
  const buckets = useBuckets(source, 'day')
  const perDay = new Map(buckets.data?.buckets.map((b) => [b.key, b.count]))
  const total = buckets.data?.total ?? 0

  // What the user may clear: the trash of the accounts they own (every one, for the super administrator).
  const shown = (accounts ?? []).filter((a) => !accountId || a.id === accountId)
  const mine = shown.filter((a) => canRemove(a.access, user.role)).map((a) => a.id)
  const partly = mine.length < shown.length
  const mineKey = mine.join(',')
  const clearableSource = useMemo(
    () => listSource({ area: 'trash', order: 'removed', accounts: mineKey.split(',') }),
    [mineKey],
  )
  const clearable = useQuery({
    queryKey: libraryKeys.buckets(clearableSource, 'none'),
    queryFn: ({ signal }) => libraryApi.buckets(clearableSource, 'none', { signal }),
    enabled: partly && mine.length > 0,
  })
  const mayClear = partly ? (mine.length > 0 ? (clearable.data?.total ?? 0) : 0) : total

  const [emptying, setEmptying] = useState(false)
  const empty = useEmptyTrash()
  const reasonId = useId()
  // Once the trash is empty, its button is gone: focus goes to the page's heading.
  const refocus = useRef(false)
  useEffect(() => {
    if (!refocus.current || emptying || buckets.isFetching) return
    refocus.current = false
    if (total === 0) focusHeading()
  }, [emptying, buckets.isFetching, total])

  const now = new Date()
  const header = (day: string, items: readonly AssetSummary[]) => {
    const count = perDay.get(day) ?? items.length
    const first = items[0]
    const left = first ? purgeTime(first, trashDays) : null
    return (
      <DayHeading
        title={removedHeading(t, day, now, i18n.language)}
        line={removedByLine(t, i18n.language, items, accounts)}
        count={t('{n} items', { count, n: formatNumber(count), defaultValue_one: '{n} item' })}
        extra={left === null ? undefined : daysLeftLabel(t, daysLeft(left, now))}
      />
    )
  }
  const badge = (item: AssetSummary) => {
    const left = purgeTime(item, trashDays)
    return left === null ? null : daysLeftLabel(t, daysLeft(left, now))
  }

  const actions =
    total > 0 ? (
      <>
        {selection.active ? null : <Button onClick={selection.start}>{t('Select')}</Button>}
        <Button
          variant="danger-ghost"
          className="border-st-err-dot"
          disabled={mayClear === 0}
          aria-describedby={mayClear === 0 ? reasonId : undefined}
          onClick={() => {
            empty.reset()
            setEmptying(true)
          }}
        >
          {t('Empty the trash')}
        </Button>
        {mayClear === 0 ? (
          <Reason id={reasonId} className="md:max-w-[260px] md:basis-auto">
            {t("Only the account's owner or the super administrator can clear its trash.")}
          </Reason>
        ) : null}
      </>
    ) : null

  const kept = partly ? total - mayClear : 0
  const emptyNotes =
    kept > 0 || empty.isError ? (
      <div className="flex flex-col gap-2">
        {kept > 0 ? (
          <p className="text-sm">
            {t(
              '{n} more items belong to iCloud accounts you only view; they stay in the trash for their owner to decide.',
              {
                count: kept,
                n: formatNumber(kept),
                defaultValue_one:
                  '{n} more item belongs to an iCloud account you only view; it stays in the trash for its owner to decide.',
              },
            )}
          </p>
        ) : null}
        {empty.isError ? (
          <p role="alert" className="text-sm text-st-err">
            {errorMessage(t, empty.error)}
          </p>
        ) : null}
      </div>
    ) : null

  return (
    <PageBody className="md:gap-[22px] md:pt-6">
      <PageIntro
        title={title}
        description={t(
          "Photos removed from the vault stay here for {days} days, then are deleted from the NAS. Only the vault is affected; photos in iCloud don't change.",
          { days },
        )}
        actions={actions}
      />
      {accountName ? <FilterNote name={accountName} onClear={showAll} /> : null}
      {selection.active ? (
        <TrashBar
          items={[...selection.items.values()]}
          onClear={selection.clear}
          onDone={selection.exit}
        />
      ) : null}
      {buckets.isError ? (
        <ErrorState
          as="h2"
          title={t("Couldn't load the trash")}
          action={
            <Button size="sm" onClick={() => void buckets.refetch()}>
              {t('Try again')}
            </Button>
          }
        >
          {errorMessage(t, buckets.error)}
        </ErrorState>
      ) : (
        <PhotoGrid
          source={source}
          label={title}
          header={header}
          badge={badge}
          empty={
            <EmptyBox icon={<TrashIcon />} title={t('The trash is empty')}>
              {t(
                'Choose “Remove from the vault” in the viewer or while selecting, and photos wait here for {days} days first; you can restore them all that time.',
                { days },
              )}
            </EmptyBox>
          }
        />
      )}
      <ConfirmDialog
        open={emptying}
        onOpenChange={setEmptying}
        title={t('Empty the trash?')}
        description={t(
          "The {n} items in the trash are deleted from the NAS and can't be restored. Photos in iCloud aren't affected.",
          {
            count: mayClear,
            n: formatNumber(mayClear),
            defaultValue_one:
              "The {n} item in the trash is deleted from the NAS and can't be restored. Photos in iCloud aren't affected.",
          },
        )}
        confirmLabel={t('Empty the trash')}
        pending={empty.isPending}
        onConfirm={() => {
          // Only what the page shows: the accounts it is narrowed to, and only those the user may clear.
          empty.mutate(partly || accountId ? mine : undefined, {
            onSuccess: (result) => {
              setEmptying(false)
              selection.exit()
              refocus.current = true
              toast({
                title: t('Cleared {n} items', {
                  count: result.purged,
                  n: formatNumber(result.purged),
                  defaultValue_one: 'Cleared {n} item',
                }),
              })
            },
          })
        }}
      >
        {emptyNotes}
      </ConfirmDialog>
    </PageBody>
  )
}
