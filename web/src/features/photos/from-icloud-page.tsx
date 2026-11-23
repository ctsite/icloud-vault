import { useTranslation } from 'react-i18next'

import { AlbumsPlaceholder } from './placeholder-page'

export function Component() {
  const { t } = useTranslation()
  return <AlbumsPlaceholder title={t('placeholder.pages.fromIcloud')} />
}
