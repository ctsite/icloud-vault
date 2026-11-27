/**
 * What the files' trash and "Recently deleted in iCloud" share: the toolbar
 * and the page's head (title, what the list is, its action), a filter by
 * drive when the user sees two or more, and a row's menu.
 */
import type { ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { driveName } from './text'
import { FilesToolbar, type FilesPlace } from './toolbar'

import type { DriveLocation } from '@/api/types'
import { ChevronDownIcon, MoreIcon } from '@/components/icons/icons'
import { PageBody } from '@/components/shell/page'
import { usePageTitle } from '@/components/shell/page-title'
import { PersonAvatar } from '@/components/ui/avatar'
import { Button } from '@/components/ui/button'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { useIsDesktop } from '@/lib/hooks'
import { cn } from '@/lib/utils'

export function FilesListShell({
  place,
  title,
  description,
  tools,
  actions,
  selecting,
  children,
}: {
  place: FilesPlace
  title: string
  description: string
  /** On the toolbar's right (desktops) or the top right (phones). */
  tools?: ReactNode
  /** Beside the title. */
  actions?: ReactNode
  selecting: boolean
  children: ReactNode
}) {
  usePageTitle(title)
  const desktop = useIsDesktop()
  return (
    <>
      <FilesToolbar place={place} tools={tools} phoneTools={tools} />
      <PageBody className={cn('gap-5 md:gap-5 md:pt-4', selecting && 'pb-40')}>
        <div className="flex flex-wrap items-end gap-3">
          <div className="min-w-0 flex-[1_1_420px]">
            <h1 className="text-xl md:text-[28px] md:leading-9">{title}</h1>
            <p className="max-w-[72ch] text-sm text-muted-foreground">{description}</p>
          </div>
          {desktop ? actions : null}
        </div>
        {desktop ? null : actions ? <div className="flex flex-wrap gap-2">{actions}</div> : null}
        {children}
      </PageBody>
    </>
  )
}

/** Narrows the list to one drive; only for two drives or more. */
export function DriveFilter({
  drives,
  value,
  onChange,
}: {
  drives: readonly DriveLocation[]
  value: string | null
  onChange: (accountId: string | null) => void
}) {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  const open = drives.filter((d) => d.state !== 'off')
  if (open.length < 2) return null
  const selected = open.find((d) => d.accountId === value) ?? null
  const label = selected ? driveName(t, selected.name) : t('All drives')
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant={desktop ? 'on-glass' : 'glass'}
          className={desktop ? 'h-10 gap-1.5 px-3' : 'h-12 max-w-[11rem] gap-1.5 px-3.5'}
        >
          <span className="sr-only">{t('Drive: {drive}', { drive: label })}</span>
          <span aria-hidden="true" className="truncate">
            {label}
          </span>
          <ChevronDownIcon size={16} />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuRadioGroup
          value={value ?? 'all'}
          onValueChange={(next) => onChange(next === 'all' ? null : next)}
        >
          <DropdownMenuRadioItem value="all">{t('All drives')}</DropdownMenuRadioItem>
          {open.map((drive) => (
            <DropdownMenuRadioItem key={drive.accountId} value={drive.accountId}>
              <PersonAvatar size="sm" person={drive.owner} />
              {driveName(t, drive.name)}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

/** A row's menu of actions. */
export function RowMenu({ name, children }: { name: string; children: ReactNode }) {
  const { t } = useTranslation()
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button variant="ghost" size="icon-sm" aria-label={t('Actions for {name}', { name })}>
          <MoreIcon size={18} />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">{children}</DropdownMenuContent>
    </DropdownMenu>
  )
}
