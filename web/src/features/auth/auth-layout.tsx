import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { useSetLanguage } from '@/app/preferences'
import { resources, type Language } from '@/i18n'
import { cn } from '@/lib/utils'

/** The other language, in its own name, for the language link on public pages. */
export function LanguageLink({ className }: { className?: string }) {
  const { i18n } = useTranslation()
  const setLanguage = useSetLanguage()
  const other: Language = i18n.language === 'en' ? 'zh-TW' : 'en'
  return (
    <button
      type="button"
      lang={other}
      onClick={() => setLanguage(other)}
      className={cn(
        'inline-flex min-h-11 items-center border-0 bg-transparent p-0 text-cap text-primary underline decoration-1 underline-offset-[3px] md:min-h-8',
        className,
      )}
    >
      {resources[other].translation.meta.nativeName}
    </button>
  )
}

/** Footer of the public pages: the statement that the product is not Apple's. */
export function PublicFooter({ withLanguage = true }: { withLanguage?: boolean }) {
  const { t } = useTranslation()
  return (
    <footer className="flex w-full max-w-[640px] flex-wrap items-center justify-center gap-x-5 gap-y-2 pt-4 pb-7 text-center">
      <p className="text-cap text-muted-foreground">{t('app.disclaimer')}</p>
      {withLanguage ? <LanguageLink /> : null}
    </footer>
  )
}

/** Sign-in layout: the mark, a centred 400 px column, the footer. */
export function AuthLayout({ children }: { children: ReactNode }) {
  return (
    <div className="flex min-h-dvh flex-col items-center px-4">
      {children}
      <PublicFooter />
    </div>
  )
}
