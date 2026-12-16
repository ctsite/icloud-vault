import type { TFunction } from 'i18next'
import { useId } from 'react'
import { useTranslation } from 'react-i18next'

import { notificationKinds } from './notification-kinds'

import { errorMessage } from '@/api/errors'
import { useSaveNotificationChoice } from '@/api/personal'
import { useSession } from '@/api/queries'
import type { NotificationKind, Role } from '@/api/types'
import { Alert } from '@/components/ui/alert'
import { Row } from '@/components/ui/row-link'
import { Switch } from '@/components/ui/switch'

function kindTitle(t: TFunction, kind: NotificationKind): string {
  switch (kind) {
    case 'accountProblems':
      return t('Account problems')
    case 'syncReports':
      return t('Sync reports')
    case 'system':
      return t('System', { context: 'notifications' })
  }
}

/** What each kind is, for whom, and where it goes. */
function kindDescription(t: TFunction, kind: NotificationKind, role: Role): string {
  const administrator = role !== 'user'
  switch (kind) {
    case 'accountProblems':
      return administrator
        ? t(
            'An iCloud account needs signing in again or keeps failing to sync, or freeing iCloud storage ended early. The notification centre always shows these; when on, they also go to your channels.',
          )
        : t(
            "One of your iCloud accounts needs signing in again or keeps failing to sync, freeing iCloud storage ended early, or the disk with an account's folder is almost full. The notification centre always shows these; when on, they also go to your channels.",
          )
    case 'syncReports':
      return administrator
        ? t(
            'Each finished sync of every iCloud account, and the first sync of a newly linked one, in the notification centre and on your channels; when freeing iCloud storage finishes, also on your channels.',
          )
        : t(
            'Each finished sync of your iCloud accounts, in the notification centre and on your channels; when freeing iCloud storage finishes, also on your channels.',
          )
    case 'system':
      return t(
        'HTTPS certificates, network settings, updates and disks that are almost full. The notification centre always shows these; when on, they also go to your channels.',
      )
  }
}

/** The notification switches on Me, saved as soon as they change. */
export function NotificationChoices() {
  const { t } = useTranslation()
  // Not useCurrentUser: this can render once more as the session ends, before Me goes away.
  const user = useSession().data?.user
  const { save, error } = useSaveNotificationChoice()
  const id = useId()
  if (!user) return null
  const choices = user.preferences.notifications
  return (
    <>
      <div className="overflow-hidden rounded-xl border border-border bg-card">
        {notificationKinds(user.role).map((kind) => (
          <Row key={kind} className="py-3">
            <span className="flex flex-1 flex-col gap-0.5">
              <span id={`${id}-${kind}`}>{kindTitle(t, kind)}</span>
              <span id={`${id}-${kind}-about`} className="text-cap text-muted-foreground">
                {kindDescription(t, kind, user.role)}
              </span>
            </span>
            <Switch
              checked={choices[kind]}
              aria-labelledby={`${id}-${kind}`}
              aria-describedby={`${id}-${kind}-about`}
              onCheckedChange={(on) => save(kind, on)}
            />
          </Row>
        ))}
      </div>
      {error ? (
        <Alert tone="err" role="alert">
          <span className="flex flex-col">
            <span className="font-semibold">{t("Your change wasn't saved")}</span>
            <span>{errorMessage(t, error)}</span>
          </span>
        </Alert>
      ) : null}
    </>
  )
}
