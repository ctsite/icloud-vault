import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'
import { Link, Navigate, useParams } from 'react-router'

import { ChannelsSection } from './channels-section'
import { GeneralSection } from './general-section'
import { NetworkSection } from './network-section'
import { RootsSection } from './roots-section'
import { SecuritySection } from './security-section'
import { isSection, sectionLabel, systemSections, type SystemSection } from './sections'

import { useAttention } from '@/api/queries'
import { paths } from '@/app/paths'
import { PageBody, PageHeader } from '@/components/shell/page'
import { RowLink } from '@/components/ui/row-link'
import { Dot } from '@/components/ui/status'
import { navLabel } from '@/i18n/labels'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

function SectionContent({ section }: { section: SystemSection }) {
  switch (section) {
    case 'network':
      return <NetworkSection />
    case 'security':
      return <SecuritySection />
    case 'storage':
      return <RootsSection />
    case 'notifications':
      return <ChannelsSection />
    case 'general':
      return <GeneralSection />
  }
}

function WarningDot() {
  const { t } = useTranslation()
  return (
    <>
      <Dot tone="warn" aria-hidden="true" />
      <span className="sr-only">{`, ${t('Needs attention')}`}</span>
    </>
  )
}

/**
 * Desktop: the sections as a row of segments above the chosen one (the
 * settings space has one side list already; no second one beside it).
 */
function DesktopLayout({ section, warning }: { section: SystemSection; warning: boolean }) {
  const { t } = useTranslation()
  return (
    <div className="flex max-w-[880px] flex-col gap-6">
      <nav
        aria-label={t('Sections of system settings')}
        className="flex w-fit max-w-full gap-0.5 overflow-x-auto rounded-full bg-muted p-[3px] [scrollbar-width:none]"
      >
        {systemSections.map((s) => (
          <Link
            key={s}
            to={paths.system(s)}
            aria-current={s === section ? 'page' : undefined}
            className={cn(
              'inline-flex h-[34px] shrink-0 items-center gap-1.5 rounded-full px-3.5 text-[13.5px] font-medium whitespace-nowrap text-muted-foreground hover:text-foreground',
              'aria-[current=page]:bg-card aria-[current=page]:font-semibold aria-[current=page]:text-foreground aria-[current=page]:shadow-e1',
            )}
          >
            {sectionLabel(t, s)}
            {s === 'network' && warning ? <WarningDot /> : null}
          </Link>
        ))}
      </nav>
      <div className="min-w-0">
        <SectionContent section={section} />
      </div>
    </div>
  )
}

/** Phones: the list of sections, then one section on its own page. */
function PhoneList({ warning }: { warning: boolean }) {
  const { t } = useTranslation()
  return (
    <nav aria-label={t('Sections of system settings')}>
      <div className="overflow-hidden rounded-xl border border-border bg-card">
        {systemSections.map((s) => (
          <RowLink key={s} to={paths.system(s)}>
            <span className="flex-1">{sectionLabel(t, s)}</span>
            {s === 'network' && warning ? <WarningDot /> : null}
          </RowLink>
        ))}
      </div>
    </nav>
  )
}

/** Settings › System, `/settings/system` and `/settings/system/:section`. */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const params = useParams()
  const warning = (useAttention().data?.systemWarnings ?? 0) > 0
  const title = navLabel(t, 'system')
  if (params.section !== undefined && !isSection(params.section)) {
    return <Navigate to={paths.system()} replace />
  }
  const section: SystemSection | null = isSection(params.section) ? params.section : null
  let body: ReactNode
  if (desktop) {
    body = (
      <>
        <PageHeader title={title} />
        <DesktopLayout section={section ?? 'network'} warning={warning} />
      </>
    )
  } else if (section) {
    body = (
      <>
        <PageHeader title={sectionLabel(t, section)} back={{ to: paths.system(), label: title }} />
        <SectionContent section={section} />
      </>
    )
  } else {
    body = (
      <>
        <PageHeader title={title} />
        <PhoneList warning={warning} />
      </>
    )
  }
  return <PageBody>{body}</PageBody>
}
