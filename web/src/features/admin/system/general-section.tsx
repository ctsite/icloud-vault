import { useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'

import { SectionHeading } from './parts'

import { errorMessage, fieldMessage } from '@/api/errors'
import { useInstanceSettings, useUpdateSettings } from '@/api/system'
import type { InstanceSettings } from '@/api/types'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { Select } from '@/components/ui/select'
import { ErrorState, Skeleton } from '@/components/ui/states'
import { toast } from '@/components/ui/toast'
import { languages, nativeName } from '@/i18n'

const follow = 'browser'

function GeneralForm({ settings }: { settings: InstanceSettings }) {
  const { t } = useTranslation()
  const update = useUpdateSettings()
  const [name, setName] = useState(settings.name)
  const [language, setLanguage] = useState(settings.defaultLanguage ?? follow)
  const changed =
    name.trim() !== settings.name ||
    (language === follow ? null : language) !== settings.defaultLanguage

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    update.mutate(
      { name: name.trim(), defaultLanguage: language === follow ? null : language },
      { onSuccess: () => toast({ title: t('Saved') }) },
    )
  }

  const nameError = update.isError
    ? (fieldMessage(t, update.error, 'name') ?? undefined)
    : undefined
  return (
    <form onSubmit={submit} noValidate>
      <Card className="flex flex-col gap-5 p-5">
        <Field
          label={t('Name')}
          hint={t("Shown in the browser's title bar and in authenticator apps.")}
          error={nameError}
        >
          <Input value={name} maxLength={100} onChange={(e) => setName(e.target.value)} />
        </Field>
        <Field
          label={t('Default language')}
          hint={t(
            "For people who haven't chosen a language and whose browser asks for none the website has.",
          )}
          error={update.isError ? fieldMessage(t, update.error, 'defaultLanguage') : undefined}
        >
          <Select
            value={language}
            onValueChange={setLanguage}
            className="w-full md:w-[320px]"
            options={[
              { value: follow, label: t('Follow the browser') },
              ...languages.map((tag) => ({ value: tag, label: nativeName(tag) })),
            ]}
          />
        </Field>
        {update.isError && !nameError ? (
          <p role="alert" className="text-sm text-st-err">
            {errorMessage(t, update.error)}
          </p>
        ) : null}
        <div className="flex flex-wrap gap-2">
          <Button
            type="submit"
            variant="primary"
            className="max-md:h-11"
            disabled={!changed || update.isPending}
          >
            {t('Save')}
          </Button>
          <Button
            variant="ghost"
            className="max-md:h-11"
            disabled={!changed}
            onClick={() => {
              setName(settings.name)
              setLanguage(settings.defaultLanguage ?? follow)
              update.reset()
            }}
          >
            {t('Discard changes')}
          </Button>
        </div>
      </Card>
    </form>
  )
}

/** The instance's name and default language. */
export function GeneralSection() {
  const { t } = useTranslation()
  const settings = useInstanceSettings()
  return (
    <section aria-labelledby="sys-general" className="flex flex-col gap-6">
      <SectionHeading
        id="sys-general"
        title={t('General', { context: 'settings' })}
        description={t('The name and language of this Vault for iCloud.')}
      />
      {settings.isPending ? (
        <Skeleton className="h-56 rounded-xl" />
      ) : settings.isError ? (
        <ErrorState
          title={t("Couldn't load the settings")}
          action={
            <Button size="sm" onClick={() => void settings.refetch()}>
              {t('Try again')}
            </Button>
          }
        >
          {errorMessage(t, settings.error)}
        </ErrorState>
      ) : (
        <GeneralForm settings={settings.data} />
      )}
    </section>
  )
}
