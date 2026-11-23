import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { useSetLanguage } from '@/app/preferences'
import { languages, nativeName } from '@/i18n'
import { cn } from '@/lib/utils'

/** The other languages, each in its own name, for the public pages. */
export function LanguageLinks({ className }: { className?: string }) {
  const { i18n } = useTranslation()
  const setLanguage = useSetLanguage()
  return (
    <>
      {languages
        .filter((language) => language !== i18n.language)
        .map((language) => (
          <button
            key={language}
            type="button"
            lang={language}
            onClick={() => setLanguage(language)}
            className={cn(
              'inline-flex min-h-11 items-center border-0 bg-transparent p-0 text-cap text-primary underline decoration-1 underline-offset-[3px] md:min-h-8',
              className,
            )}
          >
            {nativeName(language)}
          </button>
        ))}
    </>
  )
}

/** Footer of the public pages: the statement that the product is not Apple's. */
export function PublicFooter({ withLanguage = true }: { withLanguage?: boolean }) {
  const { t } = useTranslation()
  return (
    <footer className="flex w-full max-w-[640px] flex-wrap items-center justify-center gap-x-5 gap-y-2 pt-4 pb-7 text-center">
      <p className="text-cap text-muted-foreground">
        {t('Vault for iCloud is not affiliated with Apple. iCloud is a trademark of Apple Inc.')}
      </p>
      {withLanguage ? <LanguageLinks /> : null}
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
