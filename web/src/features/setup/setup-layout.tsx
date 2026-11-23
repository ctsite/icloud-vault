import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { PublicFooter } from '@/features/auth/auth-layout'
import { ProductMark } from '@/components/icons/product-mark'
import { usePageTitle } from '@/components/shell/page-title'
import { StepBar } from '@/components/ui/stepper'

export type SetupStep = 0 | 1 | 2 | 3

/** First-run setup: the mark, a display title, the four steps, the step's content. */
export function SetupLayout({
  step,
  title,
  lead,
  markSize = 48,
  footer = false,
  children,
}: {
  step: SetupStep
  title: string
  lead?: ReactNode
  markSize?: 40 | 48
  footer?: boolean
  children: ReactNode
}) {
  const { t } = useTranslation()
  usePageTitle(title)
  return (
    <div className="flex min-h-dvh flex-col items-center px-4">
      <main id="main" className="flex w-full max-w-[560px] flex-col gap-7 pt-10 pb-12 md:pt-14">
        <div className="flex flex-col gap-4">
          <ProductMark size={markSize} />
          <h1 className="text-display">{title}</h1>
          {lead ? <p className="text-body text-muted-foreground">{lead}</p> : null}
        </div>
        <StepBar
          label={t('setup.stepsLabel')}
          current={step}
          steps={[
            { label: t('setup.steps.code') },
            { label: t('setup.steps.admin') },
            { label: t('setup.steps.totp') },
            { label: t('setup.steps.icloud') },
          ]}
        />
        {children}
      </main>
      {footer ? <PublicFooter /> : null}
    </div>
  )
}
