import { useRef, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { useNavigate } from 'react-router'

import { useBeginActing } from './acting'
import { ActingIcon } from './acting-icon'

import { errorMessage } from '@/api/errors'
import { useCurrentUser } from '@/api/queries'
import type { AvatarColor, UserListItem } from '@/api/types'
import { paths } from '@/app/paths'
import { CalendarIcon, CheckIcon, CloseIcon, HistoryIcon, LockIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Avatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent, DialogDescription, DialogTitle } from '@/components/ui/dialog'
import { Sheet, SheetContent, SheetDescription, SheetTitle } from '@/components/ui/sheet'
import { roleInSentence } from '@/i18n/labels'
import { useIsDesktop } from '@/lib/hooks'

interface Face {
  displayName: string
  avatarColor: AvatarColor
}

function ListItem({ yes, children }: { yes: boolean; children: ReactNode }) {
  return (
    <li className="flex items-start gap-2">
      {yes ? (
        <CheckIcon size={16} className="mt-0.5 shrink-0 text-primary" />
      ) : (
        <CloseIcon size={16} className="mt-0.5 shrink-0 text-muted-foreground" />
      )}
      <span>{children}</span>
    </li>
  )
}

function Point({ icon, children }: { icon: ReactNode; children: ReactNode }) {
  return (
    <li className="flex items-start gap-2.5">
      <span className="mt-0.5 shrink-0 text-muted-foreground">{icon}</span>
      <span>{children}</span>
    </li>
  )
}

/** The person's avatar, large, with the super administrator's own on it, as the top bar shows them meanwhile. */
function Faces({ person, admin }: { person: Face; admin: Face }) {
  return (
    <span aria-hidden="true" className="relative inline-grid shrink-0">
      <Avatar
        name={person.displayName}
        colorIndex={person.avatarColor}
        className="size-[60px] text-[23px]"
      />
      <Avatar
        name={admin.displayName}
        colorIndex={admin.avatarColor}
        className="absolute -right-1.5 -bottom-1 size-[26px] text-[12.5px] shadow-[0_0_0_2px_var(--popover)]"
      />
    </span>
  )
}

/**
 * "Sign in as {name}?": whom it is for, what the super administrator may and
 * may not do as the person, and what the audit log keeps. A confirmation is
 * all it takes (no password); Cancel has the focus when it opens, so Enter
 * does not begin. Beginning goes to the timeline, as the person.
 */
export function ActingConfirmDialog({
  user,
  open,
  onOpenChange,
}: {
  user: UserListItem
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const navigate = useNavigate()
  const me = useCurrentUser()
  const begin = useBeginActing()
  const cancel = useRef<HTMLButtonElement>(null)
  const name = user.displayName
  const error = begin.error ? errorMessage(t, begin.error) : null

  function close(next: boolean) {
    if (!next) begin.reset()
    onOpenChange(next)
  }

  function start() {
    begin.mutate(user.id, { onSuccess: () => void navigate(paths.timeline) })
  }

  /** Cancel, not the page's first control, has the focus when it opens. */
  function focusCancel(event: Event) {
    event.preventDefault()
    cancel.current?.focus({ preventScroll: true })
  }

  const title = t('Sign in as {name}?', { name })
  const who = t('{login}, {role}. You are {me}.', {
    login: user.username,
    role: roleInSentence(t, user.role),
    me: me.displayName,
  })
  const description = t(
    "You'll see the photos, files and settings they can see, and what you do is done in their account.",
  )
  const noPassword = t(
    "No password needed: it starts as soon as you press the button. Only {name}'s hidden photos ask for your own password or passkey.",
    { name },
  )
  const audit = t(
    'The start and the end are written to the audit log; what you do meanwhile is written as “{admin} (as {name})”. {name} isn’t notified.',
    { admin: me.displayName, name },
  )
  const startLabel = t('Sign in as {name}', { name })
  const faces = <Faces person={user} admin={me} />
  const failed = error ? (
    <Alert tone="err" role="alert">
      <p className="text-sm">{error}</p>
    </Alert>
  ) : null

  const lists = (can: ReactNode, cannot: ReactNode) => (
    <div className="grid grid-cols-[repeat(auto-fit,minmax(min(220px,100%),1fr))] gap-x-6 gap-y-[18px] max-md:gap-3">
      <div>
        <h3 className="mb-2 text-[13px] leading-5 font-semibold text-muted-foreground">
          {t('You can')}
        </h3>
        <ul className="m-0 flex list-none flex-col gap-2 p-0 text-sm">{can}</ul>
      </div>
      <div>
        <h3 className="mb-2 text-[13px] leading-5 font-semibold text-muted-foreground">
          {t("You can't")}
        </h3>
        <ul className="m-0 flex list-none flex-col gap-2 p-0 text-sm">{cannot}</ul>
      </div>
    </div>
  )

  if (desktop) {
    return (
      <Dialog open={open} onOpenChange={close}>
        <DialogContent className="max-w-[600px] gap-[18px] p-6" onOpenAutoFocus={focusCancel}>
          <div className="flex items-center gap-[18px]">
            {faces}
            <div className="flex min-w-0 flex-col gap-0.5">
              <DialogTitle className="text-xl">{title}</DialogTitle>
              <p className="text-sm text-muted-foreground">{who}</p>
            </div>
          </div>
          <DialogDescription className="text-body text-foreground">{description}</DialogDescription>
          {lists(
            <>
              <ListItem yes>
                {t('See the photos and files they can see, and change their settings')}
              </ListItem>
              <ListItem yes>
                {t('Start syncing, re-authenticate or link their iCloud accounts')}
              </ListItem>
              <ListItem yes>{t('Remove photos from the vault (to the 30-day trash)')}</ListItem>
            </>,
            <>
              <ListItem yes={false}>
                {t(
                  'See or change their sign-in and security: password, two-step verification, passkeys, signed-in browsers',
                )}
              </ListItem>
              <ListItem yes={false}>{t('Free up iCloud storage')}</ListItem>
              <ListItem yes={false}>
                {t('Create or change API tokens and webhooks in their name')}
              </ListItem>
            </>,
          )}
          <ul className="m-0 flex list-none flex-col gap-2.5 border-t border-border p-0 pt-4 text-sm">
            <Point icon={<LockIcon size={18} />}>{noPassword}</Point>
            <Point icon={<HistoryIcon size={18} />}>{audit}</Point>
            <Point icon={<CalendarIcon size={18} />}>
              {t(
                'It ends after 60 minutes without activity; every tab of this browser switches to {name} together.',
                { name },
              )}
            </Point>
          </ul>
          {failed}
          <div className="flex flex-wrap justify-end gap-3">
            {/* The ring shows wherever the dialog was opened from: it says where Enter goes. */}
            <Button
              ref={cancel}
              variant="secondary"
              className="min-w-24 focus:outline-2 focus:outline-offset-2 focus:outline-ring"
              onClick={() => close(false)}
            >
              {t('Cancel')}
            </Button>
            <Button variant="primary" disabled={begin.isPending} onClick={start}>
              <ActingIcon />
              {startLabel}
            </Button>
          </div>
        </DialogContent>
      </Dialog>
    )
  }

  return (
    <Sheet open={open} onOpenChange={close}>
      <SheetContent onOpenAutoFocus={focusCancel}>
        <div className="flex flex-col gap-3.5 px-4 pt-3.5 pb-4">
          <div className="flex items-center gap-4">
            {faces}
            <div className="flex min-w-0 flex-col">
              <SheetTitle className="text-xl">{title}</SheetTitle>
              <p className="text-sm text-muted-foreground">{who}</p>
            </div>
          </div>
          <SheetDescription className="text-sm">{description}</SheetDescription>
          {lists(
            <ListItem yes>
              {t(
                'See the photos and files they can see, change their settings, start syncing, link iCloud accounts, remove photos from the vault',
              )}
            </ListItem>,
            <>
              <ListItem yes={false}>{t('See or change their sign-in and security')}</ListItem>
              <ListItem yes={false}>{t('Free up iCloud storage')}</ListItem>
              <ListItem yes={false}>
                {t('Create or change API tokens and webhooks in their name')}
              </ListItem>
            </>,
          )}
          <p className="border-t border-border pt-3 text-cap text-muted-foreground">
            {[noPassword, audit, t('It ends after 60 minutes without activity.')].reduce(
              // A space between sentences in English, none in Chinese.
              (first, second) => t('{first} {second}', { first, second }),
            )}
          </p>
          {failed}
          <div className="flex flex-col gap-2">
            <Button variant="primary" size="lg" block disabled={begin.isPending} onClick={start}>
              <ActingIcon />
              {startLabel}
            </Button>
            <Button ref={cancel} variant="secondary" size="lg" block onClick={() => close(false)}>
              {t('Cancel')}
            </Button>
          </div>
        </div>
      </SheetContent>
    </Sheet>
  )
}
