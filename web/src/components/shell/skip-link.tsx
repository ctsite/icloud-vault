import { useTranslation } from 'react-i18next'

/** The first focusable element: jumps past the navigation to the page. */
export function SkipLink({ target = 'main' }: { target?: string }) {
  const { t } = useTranslation()
  return (
    <a
      href={`#${target}`}
      onClick={(event) => {
        const main = document.getElementById(target)
        if (!main) return
        event.preventDefault()
        main.focus()
      }}
      className="sr-only fixed top-3 left-3 z-[80] rounded-lg bg-primary px-4 py-2.5 text-sm font-semibold text-primary-foreground shadow-e2 focus:not-sr-only"
    >
      {t('Skip to main content')}
    </a>
  )
}
