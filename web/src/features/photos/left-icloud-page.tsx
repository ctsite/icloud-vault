/**
 * Recently deleted in iCloud: the photos that left iCloud in the last 30
 * days and are still in the vault, by the day they left, naming the iCloud
 * account. A quiet place for tidying up when there is time, not a to-do
 * list: no counts anywhere lead here. Chosen photos can be removed from the
 * vault (to the trash first); whatever is left stays for good.
 */
import { useMemo } from 'react'
import { useTranslation } from 'react-i18next'

import { errorMessage } from '@/api/errors'
import { useBuckets } from '@/api/library'
import { useAccounts } from '@/api/queries'
import type { AssetSummary } from '@/api/types'
import { HistoryIcon } from '@/components/icons/icons'
import { PageBody } from '@/components/shell/page'
import { Button } from '@/components/ui/button'
import { ErrorState } from '@/components/ui/states'
import { useGridSelection } from '@/features/library/grid/selection'
import { listSource } from '@/features/library/list-source'
import { PhotoGrid } from '@/features/library/photo-grid'
import { formatNumber } from '@/lib/format'

import { focusHeading, startSelecting, useListAccount } from './trash/hooks'
import { LeftBar } from './trash/left-bar'
import { DayHeading, EmptyBox, FilterNote, PageIntro } from './trash/parts'
import { leftHeading, leftLine, reviewDays, reviewFrom } from './trash/trash-text'

export function Component() {
  const { t, i18n } = useTranslation()
  const accounts = useAccounts().data?.items
  const { accountId, name: accountName, showAll } = useListAccount()
  const selection = useGridSelection()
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
  const total = buckets.data?.total ?? 0

  const chosen = [...selection.items.values()]
  const now = new Date()

  const header = (day: string, items: readonly AssetSummary[]) => (
    <DayHeading
      title={leftHeading(day, now, i18n.language)}
      line={leftLine(i18n.language, items, accounts)}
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
            <Button onClick={() => startSelecting(selection.start, title)}>{t('Select')}</Button>
          ) : undefined
        }
      />
      {accountName ? <FilterNote name={accountName} onClear={showAll} /> : null}
      {selection.active ? (
        <LeftBar
          items={chosen}
          onCancel={selection.exit}
          onDone={() => {
            selection.exit()
            focusHeading()
          }}
        />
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
          selection={selection}
          scrubber={false}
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
    </PageBody>
  )
}
