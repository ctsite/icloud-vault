import { useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { Navigate, useNavigate } from 'react-router'

import { SetupLayout } from './setup-layout'

import { errorMessage } from '@/api/errors'
import { useSetupStatus, useVerifySetupCode } from '@/api/queries'
import { Badge } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { dynamicT } from '@/i18n/dynamic'

/** Setup step 1: prove access to the host with the code from the log or the QTS page. */
export function Component() {
  const { t } = useTranslation()
  const navigate = useNavigate()
  const status = useSetupStatus()
  const verify = useVerifySetupCode()
  const [code, setCode] = useState('')
  const [empty, setEmpty] = useState(false)

  if (status.data?.step === 'admin') return <Navigate to="/setup/admin" replace />

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!code.trim()) {
      setEmpty(true)
      return
    }
    verify.mutate(code.trim(), { onSuccess: () => void navigate('/setup/admin') })
  }

  const error = empty
    ? t('errors.setup.code_required')
    : verify.error
      ? errorMessage(dynamicT(t), verify.error)
      : undefined

  return (
    <SetupLayout step={0} title={t('setup.code.title')} lead={t('setup.code.lead')} footer>
      <form
        noValidate
        onSubmit={submit}
        className="flex flex-col gap-5 rounded-xl border border-border bg-card p-6"
      >
        <Field label={t('setup.code.label')} hint={t('setup.code.hint')} error={error}>
          <Input
            size="lg"
            className="mono text-[18px] tracking-[0.06em] md:text-[18px]"
            autoComplete="off"
            autoCapitalize="characters"
            spellCheck={false}
            placeholder="XXXX-XXXX-XXXX"
            value={code}
            onChange={(event) => {
              setCode(event.target.value)
              setEmpty(false)
            }}
          />
        </Field>
        <div className="flex flex-col gap-3.5">
          <p className="text-sm font-semibold">{t('setup.code.whereTitle')}</p>
          <div className="flex gap-3">
            <Badge className="flex-none">QNAP</Badge>
            <p className="text-sm">{t('setup.code.qnap')}</p>
          </div>
          <div className="flex items-start gap-3">
            <Badge className="flex-none">Docker</Badge>
            <div className="flex min-w-0 flex-1 flex-col gap-2">
              <p className="text-sm">{t('setup.code.docker')}</p>
              <p className="rounded-lg border border-border bg-muted px-3 py-2.5 font-mono text-[13.5px] break-words">
                docker logs icloud-vault
              </p>
            </div>
          </div>
        </div>
        <Button type="submit" variant="primary" size="lg" block disabled={verify.isPending}>
          {t('setup.code.submit')}
        </Button>
      </form>
    </SetupLayout>
  )
}
