import { useQueryClient } from '@tanstack/react-query'
import { useEffect, useRef, useState } from 'react'
import { Trans, useTranslation } from 'react-i18next'
import { Link, useNavigate } from 'react-router'

import { actingOf } from './acting'

import { onUserChanged, type UserChange } from '@/api/client'
import { queryKeys, useSession } from '@/api/queries'
import type { ActingEndReason } from '@/api/types'
import { paths } from '@/app/paths'
import { CheckIcon, InfoCircleIcon, UndoIcon } from '@/components/icons/icons'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { toast } from '@/components/ui/toast'

/** The reasons a page learns that signing in as someone ended (`409 auth.user_changed`). */
const endReasons = new Set<string>([
  'stopped',
  'idle',
  'signed_out',
  'role_transferred',
  'user_disabled',
  'user_deleted',
])

interface Ended {
  /** Who the page was signed in as. */
  person: { id: string; name: string }
  reason: ActingEndReason
  /** Who the session is now. */
  now: string
}

function why(t: ReturnType<typeof useTranslation>['t'], ended: Ended): string {
  const name = ended.person.name
  switch (ended.reason) {
    case 'idle':
      return t('Nothing was done for 60 minutes, so it ended by itself.')
    case 'user_disabled':
      return t('{name} was disabled, so it ended.', { name })
    case 'user_deleted':
      return t('{name} was deleted, so it ended.', { name })
    case 'role_transferred':
      return t('The super administrator role moved to someone else, so it ended.')
    case 'signed_out':
      return t('This browser signed out and signed in again.')
    case 'stopped':
    case 'session_expired':
      return t('You went back to your own account in another tab or window.')
  }
}

/**
 * What the page does when a request finds the session is someone else by
 * now (`409 auth.user_changed`; nothing was done): it reads the session again
 * and starts over on the timeline, and says why when signing in as someone
 * ended. The other tabs of the browser do the same on their next request.
 */
export function UserChanges() {
  const { t } = useTranslation()
  const client = useQueryClient()
  const navigate = useNavigate()
  const session = useSession().data
  const acting = actingOf(session)
  const last = useRef(acting)
  useEffect(() => {
    last.current = acting
  })
  const [ended, setEnded] = useState<Ended | null>(null)

  useEffect(
    () =>
      onUserChanged((change: UserChange) => {
        const was = last.current
        void client.invalidateQueries({ queryKey: queryKeys.session })
        void navigate(paths.timeline, { replace: true })
        if (was && change.reason && endReasons.has(change.reason)) {
          setEnded({
            person: { id: was.person.id, name: was.person.displayName },
            reason: change.reason as ActingEndReason,
            now: change.name,
          })
        } else if (change.reason === 'started') {
          toast({
            title: t('Another tab began signing in as {name}; this one follows.', {
              name: change.name,
            }),
          })
        }
      }),
    [client, navigate, t],
  )

  const user = session?.user
  const admin = user?.role === 'admin' || user?.role === 'super_admin'
  if (!ended) return null
  const name = ended.person.name
  const own = ended.reason !== 'signed_out'
  return (
    <Dialog open onOpenChange={(open) => (open ? undefined : setEnded(null))}>
      <DialogContent role="alertdialog" className="max-w-[520px] gap-4 p-6">
        <div className="flex gap-4">
          <span className="inline-grid size-11 shrink-0 place-items-center rounded-[13px] bg-muted">
            <UndoIcon size={24} />
          </span>
          <div className="flex min-w-0 flex-col gap-1.5">
            <DialogTitle>{t('Signing in as {name} has ended', { name })}</DialogTitle>
            <DialogDescription className="text-foreground">
              {why(t, ended)}{' '}
              {own
                ? t('This is your own account again ({name}).', { name: ended.now })
                : t('This browser is signed in as {name} now.', { name: ended.now })}
            </DialogDescription>
          </div>
        </div>
        <ul className="m-0 flex list-none flex-col gap-2.5 p-0 pl-[60px] text-sm max-md:pl-0">
          <li className="flex gap-2.5">
            <InfoCircleIcon size={18} className="mt-0.5 shrink-0 text-muted-foreground" />
            <span>
              {t(
                "A step sent after it ended wasn't done. To do it still, do it in your own account, or sign in as {name} again.",
                { name },
              )}
            </span>
          </li>
          <li className="flex gap-2.5">
            <CheckIcon size={18} className="mt-0.5 shrink-0 text-muted-foreground" />
            <span>
              {t("This browser's other tabs went back to {name} too.", { name: ended.now })}
            </span>
          </li>
        </ul>
        <div className="flex flex-wrap items-center gap-2.5 border-t border-border pt-4">
          <p className="min-w-0 flex-[1_1_140px] text-cap text-muted-foreground">
            {admin ? (
              <Trans
                i18nKey="The start and the end are in the <a>audit log</a>."
                components={{
                  a: (
                    <Link
                      to={`${paths.audit}?kind=acting`}
                      className="text-primary underline underline-offset-[3px]"
                      onClick={() => setEnded(null)}
                    />
                  ),
                }}
              />
            ) : null}
          </p>
          {admin && ended.reason !== 'user_deleted' ? (
            <Button
              variant="ghost"
              onClick={() => {
                setEnded(null)
                void navigate(paths.user(ended.person.id))
              }}
            >
              {t("{name}'s user page", { name })}
            </Button>
          ) : null}
          <Button variant="primary" onClick={() => setEnded(null)}>
            {t('Got it')}
          </Button>
        </div>
      </DialogContent>
    </Dialog>
  )
}
