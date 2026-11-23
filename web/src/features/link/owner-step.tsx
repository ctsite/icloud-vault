import { useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { FlowFrame } from './flow-frame'
import { stepFormId, type StepProps } from './step-types'

import { useCurrentUser, useSuperAdministrator } from '@/api/queries'
import { Avatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import { Field, hintClass, labelClass } from '@/components/ui/field'
import { Select } from '@/components/ui/select'

/** Administrators only: who owns the account and who else may see its photos. */
export function OwnerStep({ frame, context, draft, update, next }: StepProps) {
  const { t } = useTranslation()
  const me = useCurrentUser()
  const superAdmin = useSuperAdministrator()
  const [error, setError] = useState<string | null>(null)
  const viewers = context.people.filter(
    (person) => person.id !== draft.ownerId && person.id !== superAdmin?.id,
  )
  const selfAsViewer = draft.viewerIds.includes(me.id) && draft.ownerId !== me.id

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!draft.ownerId) {
      setError(t('Choose who owns this iCloud account.'))
      document.getElementById('link-owner')?.focus()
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
          <p className="text-body text-muted-foreground">
            {t(
              'The owner manages this account and is the only one who can free up its iCloud storage. Viewers only see its photos.',
            )}
          </p>
        </div>
        <Field id="link-owner" label={t('Owner')} error={error ?? undefined}>
          <Select
            className="w-full"
            placeholder={t('Choose a user')}
            value={draft.ownerId ?? ''}
            onValueChange={(ownerId) => {
              setError(null)
              update({
                ownerId,
                viewerIds: draft.viewerIds.filter((id) => id !== ownerId),
              })
            }}
            options={context.people.map((person) => ({
              value: person.id,
              label: person.displayName,
            }))}
          />
        </Field>
        <fieldset className="m-0 flex min-w-0 flex-col gap-1 border-0 p-0">
          <legend className={`${labelClass} mb-1.5 p-0`}>{t('Viewers')}</legend>
          {viewers.length === 0 ? (
            <p className="text-sm text-muted-foreground">{t('Nobody else to add.')}</p>
          ) : (
            <div className="flex flex-col overflow-hidden rounded-xl border border-border bg-card">
              {viewers.map((person) => (
                <label
                  key={person.id}
                  className="flex min-h-14 cursor-pointer items-center gap-3 px-4 py-2 [&+&]:border-t [&+&]:border-border"
                >
                  <Checkbox
                    checked={draft.viewerIds.includes(person.id)}
                    onChange={(event) =>
                      update({
                        viewerIds: event.target.checked
                          ? [...draft.viewerIds, person.id]
                          : draft.viewerIds.filter((id) => id !== person.id),
                      })
                    }
                  />
                  <Avatar name={person.displayName} colorIndex={person.avatarColor} size="sm" />
                  <span className="flex-1 text-sm">
                    {person.id === me.id
                      ? t('{name} (you)', { name: person.displayName })
                      : person.displayName}
                  </span>
                </label>
              ))}
            </div>
          )}
          <p className={hintClass}>
            {superAdmin
              ? t(
                  "The super administrator, {name}, sees every account's photos without being added.",
                  {
                    name: superAdmin.displayName,
                  },
                )
              : null}
          </p>
          {selfAsViewer ? (
            <p className={hintClass}>
              {t('Adding yourself as a viewer is written to the audit log.')}
            </p>
          ) : null}
        </fieldset>
      </form>
    </FlowFrame>
  )
}
