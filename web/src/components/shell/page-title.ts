import { useEffect } from 'react'
import { useTranslation } from 'react-i18next'

import { productName } from '@/i18n'

/** Sets the document title: "Page · Vault for iCloud". */
export function usePageTitle(page: string | null): void {
  const { t } = useTranslation()
  useEffect(() => {
    document.title = page ? t('{page} · Vault for iCloud', { page }) : productName
  }, [page, t])
}
