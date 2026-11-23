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
import { navItemClass } from '@/components/shell/sidebar'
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

/** Desktop: the sections on the left, the chosen one beside them. */
function DesktopLayout({ section, warning }: { section: SystemSection; warning: boolean }) {
  const { t } = useTranslation()
  return (
    <div className="flex flex-wrap items-start gap-8">
      <nav
        aria-label={t('Sections of system settings')}
        className="flex max-w-full flex-[1_1_200px] flex-col gap-0.5"
      >
        {systemSections.map((s) => (
          <Link
            key={s}
            to={`/admin/system/${s}`}
            aria-current={s === section ? 'page' : undefined}
            className={cn(navItemClass, 'h-auto min-h-10 py-2 whitespace-normal')}
          >
            {sectionLabel(t, s)}
            {s === 'network' && warning ? <WarningDot /> : null}
          </Link>
        ))}
      </nav>
      <div className="max-w-[880px] min-w-0 flex-[999_1_560px]">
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
          <RowLink key={s} to={`/admin/system/${s}`}>
            <span className="flex-1">{sectionLabel(t, s)}</span>
            {s === 'network' && warning ? <WarningDot /> : null}
          </RowLink>
        ))}
      </div>
    </nav>
  )
}

/** Administration › System settings, `/admin/system` and `/admin/system/:section`. */
export function Component() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const params = useParams()
  const warning = (useAttention().data?.systemWarnings ?? 0) > 0
  const title = navLabel(t, 'system')
  if (params.section !== undefined && !isSection(params.section)) {
    return <Navigate to="/admin/system" replace />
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
        <PageHeader
          title={sectionLabel(t, section)}
          back={{ to: '/admin/system', label: title }}
          bell={false}
        />
        <SectionContent section={section} />
      </>
    )
  } else {
    body = (
      <>
        <PageHeader
          title={title}
          back={{ to: '/admin', label: t('Administration') }}
          bell={false}
        />
        <PhoneList warning={warning} />
      </>
    )
  }
  return <PageBody>{body}</PageBody>
}
