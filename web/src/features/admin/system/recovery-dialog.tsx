import { useTranslation } from 'react-i18next'

import { Button } from '@/components/ui/button'
import { ResponsiveDialog } from '@/components/ui/responsive-dialog'

import { useReturnFocus } from './use-return-focus'

const variables = [
  ['ICV_HTTP_PORT', '8484'],
  ['ICV_HTTPS', 'off'],
  ['ICV_HTTPS_PORT', '8485'],
  ['ICV_TLS_CERT', '/data/tls/fullchain.pem'],
  ['ICV_TLS_KEY', '/data/tls/privkey.pem'],
  ['ICV_HTTPS_REDIRECT', 'off'],
] as const

/** How to get back in when a network setting locks people out. */
export function RecoveryDialog({
  open,
  onOpenChange,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
}) {
  const { t } = useTranslation()
  useReturnFocus(open)
  return (
    <ResponsiveDialog
      open={open}
      onOpenChange={onOpenChange}
      title={t('Recovery')}
      description={t('Ways back in when the website cannot be reached after a network change.')}
      className="md:max-w-[560px]"
      footer={
        <Button variant="ghost" onClick={() => onOpenChange(false)}>
          {t('Close')}
        </Button>
      }
    >
      <div className="flex flex-col gap-2">
        <p className="text-sm">
          {t(
            'Put the network settings back to the defaults: HTTP on port 8484 and HTTPS off. A running service applies it within a few seconds.',
          )}
        </p>
        <pre className="m-0 overflow-x-auto rounded-lg bg-muted px-3.5 py-3 mono text-[13px] leading-5 whitespace-pre-wrap break-all">
          docker exec icloud-vault icloud-vault network reset
        </pre>
      </div>
      <div className="flex flex-col gap-2">
        <p className="text-sm">
          {t(
            'Or fix single settings with environment variables on the container; they take effect when the container starts and win over the settings on this page.',
          )}
        </p>
        <pre className="m-0 overflow-x-auto rounded-lg bg-muted px-3.5 py-3 mono text-[13px] leading-5 whitespace-pre-wrap break-all">
          {variables.map(([name, value]) => `${name}=${value}`).join('\n')}
        </pre>
      </div>
      <p className="text-sm text-muted-foreground">
        {t('Installed with the QNAP package: change the ports on the QTS page instead.')}
      </p>
    </ResponsiveDialog>
  )
}
