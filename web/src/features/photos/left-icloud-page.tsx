/**
 * Recently deleted in iCloud: the photos that left iCloud in the last 30
 * days and are still in the vault, by the day they left, naming the iCloud
 * account. A quiet place for tidying up when there is time, not a to-do
 * list: no counts anywhere lead here. Chosen photos can be removed from the
 * vault (to the trash first); whatever is left stays for good.
 */
import { useId, useMemo, useState } from 'react'
import { Trans, useTranslation } from 'react-i18next'

import { errorMessage } from '@/api/errors'
import { useBuckets } from '@/api/library'
import { useAccounts, useCurrentUser } from '@/api/queries'
import { changeCheck, useTrashDays } from '@/api/trash'
import type { AssetSummary } from '@/api/types'
import { HistoryIcon, TrashIcon } from '@/components/icons/icons'
import { PageBody } from '@/components/shell/page'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { ErrorState } from '@/components/ui/states'
import { listSource } from '@/features/library/list-source'
import { PhotoGrid } from '@/features/library/photo-grid'
import { RemoveFromVaultDialog } from '@/features/library/remove-dialog'
import { formatNumber } from '@/lib/format'

import { focusHeading, useListAccount, usePageSelection } from './trash/hooks'
import { DayHeading, EmptyBox, FilterNote, PageIntro, Reason } from './trash/parts'
import { leftHeading, leftLine, reviewDays, reviewFrom } from './trash/trash-text'

const barText = {
  strong: <span className="font-semibold" />,
  muted: <span className="text-muted-foreground" />,
}

export function Component() {
  const { t, i18n } = useTranslation()
  const user = useCurrentUser()
  const accounts = useAccounts().data?.items
  const trashDays = useTrashDays()
  const { accountId, name: accountName, showAll } = useListAccount()
  const selection = usePageSelection()
  const [removing, setRemoving] = useState(false)
  const reasonId = useId()
  const title = t('Recently deleted in iCloud')
  const from = reviewFrom()

  const source = useMemo(
    () =>
      listSource({
        order: 'left',
        inIcloud: false,
        from,
        accounts: accountId ? [accountId] : [],
      }),
    [accountId, from],
  )
  const buckets = useBuckets(source, 'day')
  const perDay = new Map(buckets.data?.buckets.map((b) => [b.key, b.count]))
  const total = buckets.data?.total ?? 0

  const chosen = [...selection.items.values()]
  const check = changeCheck(chosen, accounts, user.role)
  const now = new Date()

  const header = (day: string, items: readonly AssetSummary[]) => (
    <DayHeading
      title={leftHeading(day, now, i18n.language)}
      line={leftLine(t, i18n.language, items, accounts, perDay.get(day) ?? items.length)}
    />
  )

  return (
    <PageBody className="md:gap-[22px] md:pt-6">
      <PageIntro
        title={title}
        description={t(
          "These photos are still in the vault. Remove any you don't want to keep; whatever you leave stays for good.",
        )}
        actions={
          total > 0 && !selection.active ? (
            <Button onClick={selection.start}>{t('Select')}</Button>
          ) : undefined
        }
      />
      {accountName ? <FilterNote name={accountName} onClear={showAll} /> : null}
      {selection.active ? (
        <Card className="sticky top-0 z-10 flex flex-wrap items-center gap-x-3.5 gap-y-2.5 px-4 py-3 max-md:[&>button]:h-11">
          <p className="flex-auto text-sm tabular-nums" aria-live="polite">
            {chosen.length === 1 ? (
              <Trans
                i18nKey="<strong>{n} item selected</strong><muted>; removed items stay in the trash for {days} days first</muted>"
                values={{ n: formatNumber(chosen.length), days: formatNumber(trashDays) }}
                components={barText}
              />
            ) : (
              <Trans
                i18nKey="<strong>{n} items selected</strong><muted>; removed items stay in the trash for {days} days first</muted>"
                values={{ n: formatNumber(chosen.length), days: formatNumber(trashDays) }}
                components={barText}
              />
            )}
          </p>
          <Button variant="ghost" onClick={selection.exit}>
            {t('Cancel')}
          </Button>
          <Button
            disabled={chosen.length === 0 || !check.allowed}
            aria-describedby={check.allowed ? undefined : reasonId}
            onClick={() => setRemoving(true)}
          >
            <TrashIcon />
            {t('Remove from the vault')}
          </Button>
          {check.allowed ? null : (
            <Reason id={reasonId}>
              {t(
                '{n} of the chosen photos belong to iCloud accounts you only view. Only the owner or the super administrator can remove them from the vault.',
                { count: check.refused, n: formatNumber(check.refused) },
              )}
            </Reason>
          )}
        </Card>
      ) : null}
      {buckets.isError ? (
        <ErrorState
          as="h2"
          title={t("Couldn't load these photos")}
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
          empty={
            <EmptyBox
              icon={<HistoryIcon />}
              title={t('No photos left iCloud in the last {days} days', {
                days: formatNumber(reviewDays),
              })}
            >
              {t(
                'Photos deleted in iCloud stay in the vault. For {days} days they are also listed here, in case you want to remove them too.',
                { days: formatNumber(reviewDays) },
              )}
            </EmptyBox>
          }
        />
      )}
      {total > 0 ? (
        <p className="text-cap text-muted-foreground">
          {t(
            'Only the last {days} days are listed; earlier ones stay in the vault too, and look like any other photo in the timeline and albums.',
            { days: formatNumber(reviewDays) },
          )}
        </p>
      ) : null}
      <RemoveFromVaultDialog
        items={chosen}
        open={removing}
        onOpenChange={setRemoving}
        trashDays={trashDays}
        onRemoved={() => {
          selection.exit()
          focusHeading()
        }}
      />
    </PageBody>
  )
}
