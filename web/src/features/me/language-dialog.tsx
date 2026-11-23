import { useTranslation } from 'react-i18next'

import { useCurrentUser } from '@/api/queries'
import type { Language } from '@/api/types'
import { languageFor, useSetLanguage } from '@/app/preferences'
import { Button } from '@/components/ui/button'
import { RadioCard } from '@/components/ui/checkbox'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'
import { languages, resources } from '@/i18n'

export function LanguageDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const setLanguage = useSetLanguage()
  const value = user.preferences.language ?? 'browser'
  const choose = (next: Language | null) => setLanguage(next)
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={onOpenChange}
      title={t('me.preferences.language')}
      footer={
        <Button variant="primary" onClick={() => onOpenChange(false)}>
          {t('common.done')}
        </Button>
      }
    >
      <div
        role="radiogroup"
        aria-label={t('me.preferences.language')}
        className="flex flex-col gap-2.5"
      >
        <RadioCard
          name="language"
          value="browser"
          checked={value === 'browser'}
          onChange={() => choose(null)}
          title={t('me.preferences.followBrowser')}
          description={resources[languageFor(null)].translation.meta.nativeName}
        />
        {languages.map((language) => (
          <RadioCard
            key={language}
            name="language"
            value={language}
            lang={language}
            checked={value === language}
            onChange={() => choose(language)}
            title={resources[language].translation.meta.nativeName}
          />
        ))}
      </div>
    </ResponsiveDialog>
  )
}
