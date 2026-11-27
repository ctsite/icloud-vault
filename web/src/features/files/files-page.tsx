/**
 * Files (`/files`): opens a drive, the first one backed up (one of the
 * user's own accounts first); with none backed up yet, says how to turn
 * the backup on.
 */
import { useTranslation } from 'react-i18next'
import { Navigate } from 'react-router'

import { NothingOn } from './states'

import { errorMessage } from '@/api/errors'
import { useFileLocations } from '@/api/files'
import { useCurrentUser } from '@/api/queries'
import { paths } from '@/app/paths'
import { PageBody } from '@/components/shell/page'
import { usePageTitle } from '@/components/shell/page-title'
import { Button } from '@/components/ui/button'
import { ErrorState, Skeleton } from '@/components/ui/states'

export function Component() {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const locations = useFileLocations()
  usePageTitle(t('Files'))
  if (locations.isError) {
    return (
      <PageBody className="md:pt-6">
        <ErrorState
          as="h1"
          title={t("Couldn't load the files")}
          action={
            <Button size="sm" onClick={() => void locations.refetch()}>
              {t('Try again')}
            </Button>
          }
        >
          {errorMessage(t, locations.error)}
        </ErrorState>
      </PageBody>
    )
  }
  if (!locations.data) {
    return (
      <PageBody className="md:pt-6">
        <Skeleton className="h-72 w-full rounded-xl" />
      </PageBody>
    )
  }
  const drives = locations.data.drives
  const open = drives.filter((d) => d.state !== 'off')
  const pick =
    open.find((d) => d.owner?.id === user.id && d.rootId) ?? open.find((d) => d.rootId) ?? open[0]
  if (pick) return <Navigate to={paths.drive(pick.accountId)} replace />
  return (
    <PageBody className="md:pt-4">
      <NothingOn drives={drives} />
    </PageBody>
  )
}
