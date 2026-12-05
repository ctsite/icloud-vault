import { useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { FlowFrame } from './flow-frame'
import { stepFormId, type StepProps } from './step-types'

import { useCurrentUser } from '@/api/queries'
import { useUsers } from '@/api/users'
import { HistoryIcon } from '@/components/icons/icons'
import { Avatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { roleLabel } from '@/i18n/labels'
import { cn } from '@/lib/utils'

const rowClass =
  'flex min-h-14 items-center gap-3 border-border px-4 py-2 [&+&]:border-t has-focus-visible:outline-2 has-focus-visible:-outline-offset-2 has-focus-visible:outline-ring'

/** Administrators only: who owns the account and who else may see its photos. */
export function OwnerStep({ frame, context, draft, update, next }: StepProps) {
  const { t } = useTranslation()
  const me = useCurrentUser()
  // The roles, to tell the people apart (administrators may list the users).
  const users = useUsers()
  const roles = new Map(users.data?.items.map((u) => [u.id, u.role]))
  const [error, setError] = useState<string | null>(null)
  const viewers = context.people.filter((person) => person.id !== draft.ownerId)

  function who(id: string): string {
    const role = roles.get(id)
    const label = role ? roleLabel(t, role) : ''
    if (id !== me.id) return label
    return label ? t('{role} (you)', { role: label }) : t('You')
  }

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!draft.ownerId) {
      setError(t('Choose who owns this iCloud account.'))
      document.querySelector<HTMLInputElement>('input[name="link-owner"]')?.focus()
      return
    }
    next()
  }

  return (
    <FlowFrame
      {...frame}
      primary={
        <Button
          type="submit"
          form={stepFormId}
          variant="primary"
          size="lg"
          block
          className="md:w-auto"
        >
          {t('Next', { context: 'step' })}
        </Button>
      }
    >
      <form id={stepFormId} noValidate onSubmit={submit} className="flex flex-col gap-6">
        <div className="flex flex-col gap-2">
          <h1 className="text-xl">{t('Owner and viewers')}</h1>
          <p className="max-w-[720px] text-body text-muted-foreground">
            {draft.session
              ? t(
                  'Signed in as {appleId}. Next, decide whom this account belongs to and who else sees its photos.',
                  { appleId: draft.session.appleId },
                )
              : t('Decide whom this account belongs to and who else sees its photos.')}
          </p>
        </div>
        <div className="grid gap-6 lg:grid-cols-[minmax(0,1fr)_300px]">
          <div className="flex min-w-0 flex-col gap-6">
            <fieldset className="m-0 flex min-w-0 flex-col gap-2.5 border-0 p-0">
              <legend className="mb-2.5 flex w-full flex-wrap items-baseline gap-x-3 p-0">
                <span className="text-md">{t('Owner')}</span>
                <span className="text-sm text-muted-foreground">{t('One person')}</span>
              </legend>
              <div className="flex flex-col overflow-hidden rounded-xl border border-border bg-card">
                {context.people.map((person) => (
                  <label
                    key={person.id}
                    className={cn(
                      rowClass,
                      'cursor-pointer',
                      draft.ownerId === person.id && 'bg-primary-soft',
                    )}
                  >
                    <input
                      type="radio"
                      name="link-owner"
                      value={person.id}
                      checked={draft.ownerId === person.id}
                      className="m-0 size-[18px] shrink-0 accent-primary focus-visible:outline-none"
                      onChange={() => {
                        setError(null)
                        update({
                          ownerId: person.id,
                          viewerIds: draft.viewerIds.filter((id) => id !== person.id),
                          // The default account folder follows the owner.
                          accountFolder: null,
                        })
                      }}
                    />
                    <Avatar name={person.displayName} colorIndex={person.avatarColor} size="sm" />
                    <span className="flex min-w-0 flex-1 flex-col">
                      <span className="text-sm font-semibold">{person.displayName}</span>
                      <span className="text-cap text-muted-foreground">{who(person.id)}</span>
                    </span>
                  </label>
                ))}
              </div>
              {error ? (
                <p role="alert" className="text-cap text-st-err">
                  {error}
                </p>
              ) : null}
            </fieldset>
            <fieldset className="m-0 flex min-w-0 flex-col gap-2.5 border-0 p-0">
              <legend className="mb-2.5 flex w-full flex-wrap items-baseline gap-x-3 p-0">
                <span className="text-md">{t('Viewers')}</span>
                <span className="text-sm text-muted-foreground">
                  {t('None needed now; add them later if you like')}
                </span>
              </legend>
              {viewers.length === 0 ? (
                <p className="text-sm text-muted-foreground">{t('Nobody else to add.')}</p>
              ) : (
                <div className="flex flex-col overflow-hidden rounded-xl border border-border bg-card">
                  {viewers.map((person) => {
                    // Nobody adds themself as a viewer of an account someone else owns.
                    const self = person.id === me.id
                    const label = (
                      <>
                        <Avatar
                          name={person.displayName}
                          colorIndex={person.avatarColor}
                          size="sm"
                        />
                        <span className="flex min-w-0 flex-1 flex-col">
                          <span className="text-sm font-semibold">{person.displayName}</span>
                          <span
                            className={cn('text-cap', !self && 'text-muted-foreground')}
                            id={self ? 'link-viewer-self' : undefined}
                          >
                            {self
                              ? t(
                                  "You. Administrators can't add themselves as viewers; the owner or another administrator adds them.",
                                )
                              : who(person.id)}
                          </span>
                        </span>
                      </>
                    )
                    return self ? (
                      <div key={person.id} className={rowClass}>
                        <Checkbox
                          checked={false}
                          disabled
                          aria-label={person.displayName}
                          aria-describedby="link-viewer-self"
                        />
                        {label}
                      </div>
                    ) : (
                      <label key={person.id} className={cn(rowClass, 'cursor-pointer')}>
                        <Checkbox
                          checked={draft.viewerIds.includes(person.id)}
                          className="focus-visible:outline-none"
                          onChange={(event) =>
                            update({
                              viewerIds: event.target.checked
                                ? [...draft.viewerIds, person.id]
                                : draft.viewerIds.filter((id) => id !== person.id),
                            })
                          }
                        />
                        {label}
                      </label>
                    )
                  })}
                </div>
              )}
            </fieldset>
          </div>
          <aside className="flex min-w-0 flex-col gap-3" aria-label={t('Who does what')}>
            <div className="flex flex-col gap-3 rounded-xl border border-border bg-card p-4">
              <div>
                <h2 className="text-sm font-semibold">{t('Owner')}</h2>
                <p className="text-sm text-muted-foreground">
                  {t(
                    'Sees the photos, gets the notices to sign in again, and can change the sync settings; only the owner can free up iCloud storage for this account.',
                  )}
                </p>
              </div>
              <hr className="m-0 border-border" />
              <div>
                <h2 className="text-sm font-semibold">{t('Viewers')}</h2>
                <p className="text-sm text-muted-foreground">
                  {t("Only see this account's photos and albums, and can't change its settings.")}
                </p>
              </div>
              <hr className="m-0 border-border" />
              <div>
                <h2 className="text-sm font-semibold">
                  {t('Administrators and the super administrator')}
                </h2>
                <p className="text-sm text-muted-foreground">
                  {t(
                    "Manage its settings and syncing and see its status and figures; to see its photos they too must be added as viewers, and can't add themselves.",
                  )}
                </p>
              </div>
            </div>
            <p className="flex items-start gap-2 text-cap text-muted-foreground">
              <HistoryIcon size={16} className="mt-0.5 shrink-0" />
              <span>
                {t(
                  "Change it later in the account's Who can see it; each change is written to the audit log.",
                )}
              </span>
            </p>
          </aside>
        </div>
      </form>
    </FlowFrame>
  )
}
