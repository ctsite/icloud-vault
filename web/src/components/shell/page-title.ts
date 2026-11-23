import { useEffect } from 'react'
import { useTranslation } from 'react-i18next'

/** Sets the document title: "Page · Vault for iCloud". */
export function usePageTitle(page: string | null): void {
  const { t } = useTranslation()
  useEffect(() => {
    document.title = page ? t('app.documentTitle', { page }) : t('app.name')
  }, [page, t])
}
