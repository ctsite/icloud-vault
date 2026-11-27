/**
 * The design-system page (development and e2e builds only): every token,
 * icon and component state, drawn with the real components, for reviewing
 * them against the designs in light and dark.
 */
import './design-system.css'

import type { TFunction } from 'i18next'

import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import type { ThemePreference } from '@/api/types'
import { useSetLanguage, useSetTheme } from '@/app/preferences'
import * as Icons from '@/components/icons/icons'
import type { IconComponent } from '@/components/icons/icon'
import * as NavIcons from '@/components/icons/nav-icons'
import { ProductMark } from '@/components/icons/product-mark'
import { Alert } from '@/components/ui/alert'
import { Avatar, AvatarStack, type AvatarColor } from '@/components/ui/avatar'
import { Badge, Count } from '@/components/ui/badge'
import { Button } from '@/components/ui/button'
import { Card } from '@/components/ui/card'
import { Checkbox, CheckboxLabel, RadioCard } from '@/components/ui/checkbox'
import { Chip } from '@/components/ui/chip'
import { ConfirmDialog } from '@/components/ui/dialog'
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu'
import { Field } from '@/components/ui/field'
import { Input } from '@/components/ui/input'
import { OtpInput } from '@/components/ui/otp-input'
import { PasswordInput } from '@/components/ui/password-input'
import { Progress } from '@/components/ui/progress'
import { Select } from '@/components/ui/select'
import { SegmentedControl } from '@/components/ui/segmented'
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetTitle,
  SheetTrigger,
} from '@/components/ui/sheet'
import { EmptyState, ErrorState, Skeleton } from '@/components/ui/states'
import { Pill, StatusPill, type Tone } from '@/components/ui/status'
import { StepBar, StepList } from '@/components/ui/stepper'
import { Switch } from '@/components/ui/switch'
import { CardList, CardListItem, Table, TableScroll, Td, Th, Tr } from '@/components/ui/table'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { toast } from '@/components/ui/toast'
import { Tooltip } from '@/components/ui/tooltip'
import { VersionCompare } from '@/components/ui/version-compare'
import { usePageTitle } from '@/components/shell/page-title'
import i18n, { languages, nativeName, productName, sourceLanguage } from '@/i18n'
import { contrastRatio } from '@/lib/contrast'
import { useThemePreference } from '@/lib/theme'
import { navLabel } from '@/i18n/labels'
import { cn } from '@/lib/utils'

/**
 * The page's own text is English and never translated, so none of it ships
 * or needs translating; the components it shows still use the app's
 * translations and follow the chosen language.
 */
const english = i18n.getFixedT(sourceLanguage)

function useDs() {
  const { i18n: instance } = useTranslation()
  return { t: english, i18n: instance }
}

/** What each colour token is for. */
function tokenRole(t: TFunction, name: (typeof colorTokens)[number]): string {
  switch (name) {
    case 'background':
      return t('Page background')
    case 'foreground':
      return t('Main text')
    case 'card':
      return t('Cards, sidebar, tables')
    case 'popover':
      return t('Menus, dialogs, sheets')
    case 'muted':
      return t('Secondary background, hover')
    case 'muted-2':
      return t('Progress track, switch off')
    case 'muted-foreground':
      return t('Secondary text')
    case 'faint-foreground':
      return t('Tertiary text, placeholders')
    case 'border':
      return t('Dividers, card borders')
    case 'input':
      return t('Input and secondary button borders')
    case 'primary':
      return t('Spruce green: primary buttons, links, selection')
    case 'primary-foreground':
      return t('Text on primary buttons')
    case 'primary-soft':
      return t('Current item, selected row')
    case 'primary-soft-foreground':
      return t('Current item text')
    case 'ring':
      return t('Keyboard focus ring')
    case 'destructive':
      return t('Dangerous actions')
  }
}

const colorTokens = [
  'background',
  'foreground',
  'card',
  'popover',
  'muted',
  'muted-2',
  'muted-foreground',
  'faint-foreground',
  'border',
  'input',
  'primary',
  'primary-foreground',
  'primary-soft',
  'primary-soft-foreground',
  'ring',
  'destructive',
] as const

/** Token values as the browser resolved them, for one theme. */
function useTokenValues(dark: boolean): Record<string, string> {
  // Tokens are static per theme, so read them once.
  const [values] = useState<Record<string, string>>(() => {
    const probe = document.createElement('div')
    if (dark) probe.className = 'dark'
    document.body.append(probe)
    const style = getComputedStyle(probe)
    const read: Record<string, string> = {}
    for (const name of colorTokens) read[name] = style.getPropertyValue(`--${name}`).trim()
    probe.remove()
    return read
  })
  return values
}

function Section({
  id,
  title,
  lead,
  children,
}: {
  id: string
  title: string
  lead?: string
  children: ReactNode
}) {
  return (
    <section id={id} aria-labelledby={`${id}-h`} className="flex scroll-mt-6 flex-col gap-5">
      <div className="flex flex-wrap items-baseline gap-x-4 gap-y-1">
        <h2 id={`${id}-h`} className="text-xl">
          {title}
        </h2>
        {lead ? <p className="text-sm text-muted-foreground">{lead}</p> : null}
      </div>
      {children}
    </section>
  )
}

function Panel({
  title,
  children,
  className,
}: {
  title: string
  children: ReactNode
  className?: string
}) {
  return (
    <Card className={cn('flex flex-col gap-[18px] p-6', className)}>
      <h3 className="text-lg">{title}</h3>
      {children}
    </Card>
  )
}

function Colours() {
  const { t } = useDs()
  const light = useTokenValues(false)
  const dark = useTokenValues(true)
  return (
    <div className="grid grid-cols-[repeat(auto-fill,minmax(min(300px,100%),1fr))] gap-3">
      {colorTokens.map((name) => (
        <Card key={name} className="flex items-center gap-3.5 px-3.5 py-3">
          <span className="flex flex-none overflow-hidden rounded-lg shadow-[inset_0_0_0_1px_rgba(0,0,0,0.08)]">
            <span className="size-11" style={{ background: light[name] }} />
            <span className="size-11" style={{ background: dark[name] }} />
          </span>
          <span className="flex min-w-0 flex-col">
            <span className="text-sm font-medium mono">--{name}</span>
            <span className="text-cap text-muted-foreground mono">
              {light[name]} / {dark[name]}
            </span>
            <span className="text-cap">{tokenRole(t, name)}</span>
          </span>
        </Card>
      ))}
    </div>
  )
}

function ContrastTable() {
  const { t } = useDs()
  const light = useTokenValues(false)
  const dark = useTokenValues(true)
  const pairs: [string, string][] = [
    ['foreground', 'background'],
    ['muted-foreground', 'background'],
    ['faint-foreground', 'muted'],
    ['input', 'card'],
    ['primary-foreground', 'primary'],
    ['primary-soft-foreground', 'primary-soft'],
    ['ring', 'background'],
  ]
  const ratio = (theme: Record<string, string>, a: string, b: string) => {
    const x = theme[a]
    const y = theme[b]
    return x && y ? contrastRatio(x, y).toFixed(1) : '…'
  }
  return (
    <ul className="m-0 grid list-none grid-cols-[repeat(auto-fill,minmax(min(300px,100%),1fr))] gap-2 p-0 text-cap">
      {pairs.map(([a, b]) => (
        <li key={`${a}-${b}`} className="flex gap-2 rounded-lg bg-muted px-3 py-2">
          <span className="flex-1 mono">
            {a} / {b}
          </span>
          <span className="tabular-nums">
            {t('Light {light}:1, dark {dark}:1', {
              light: ratio(light, a, b),
              dark: ratio(dark, a, b),
            })}
          </span>
        </li>
      ))}
    </ul>
  )
}

function StatusRow({ dark }: { dark: boolean }) {
  const { t } = useDs()
  return (
    <Card className={cn('flex flex-col gap-3.5 px-6 py-5', dark && 'dark bg-card text-foreground')}>
      <p className="text-sm font-semibold">{dark ? t('Dark') : t('Light')}</p>
      <div className="flex flex-wrap gap-2.5">
        {(['ok', 'syncing', 'needs_reauth', 'error', 'disabled', 'new'] as const).map((status) => (
          <StatusPill key={status} status={status} size="lg" />
        ))}
      </div>
      <Progress value={40} tone="sync" className="max-w-[360px]" />
    </Card>
  )
}

function TypeScale() {
  const { t } = useDs()
  const rows: [string, string, string][] = [
    ['display 32/40', 'text-display', t('Welcome to Vault for iCloud')],
    ['xl 26/34', 'text-xl', t('Photos')],
    ['lg 20/28', 'text-lg', t('Needs attention', { context: 'filter' })],
    ['md 17/26', 'text-md', t('Saturday, November 22')],
    ['body 15/24', 'text-body', t('Syncing is paused; photos already backed up are safe.')],
    ['sm 14/22', 'text-sm', t("Ming's iCloud, 18,432 items")],
    ['cap 13/20', 'text-cap text-muted-foreground', t('Today 03:12, next tomorrow 03:00')],
    ['micro 12/16', 'text-micro tabular-nums', t('0:42  1,284 / 3,208')],
  ]
  return (
    <Card className="flex flex-col">
      {rows.map(([spec, cls, sample]) => (
        <div key={spec} className="flex items-baseline gap-5 border-b border-border px-5 py-3.5">
          <span className="w-[132px] flex-none text-cap text-muted-foreground mono">{spec}</span>
          <span className={cn('min-w-0', cls)}>{sample}</span>
        </div>
      ))}
      <div className="flex items-baseline gap-5 px-5 py-3.5">
        <span className="w-[132px] flex-none text-cap text-muted-foreground mono">mono 13.5</span>
        <span className="mono">2026/11/23/IMG_5012.HEIC</span>
      </div>
    </Card>
  )
}

function SpaceRadiiShadows() {
  const { t } = useDs()
  const radii: [string, string, string][] = [
    ['4', 'rounded-photo', t('Photo tiles')],
    ['8', 'rounded-lg', t('Controls')],
    ['12', 'rounded-xl', t('Cards, covers')],
    ['16', 'rounded-2xl', t('Dialogs')],
    ['20', 'rounded-t-[20px]', t('Bottom sheets')],
    [t('Full'), 'rounded-full', t('Labels, chips')],
  ]
  return (
    <div className="flex flex-col gap-5">
      <Card className="flex flex-col gap-2.5 p-5">
        {[4, 8, 12, 16, 20, 24, 32, 40, 48, 64].map((value) => (
          <div key={value} className="flex items-center gap-4">
            <span className="w-10 text-right text-cap text-muted-foreground tabular-nums mono">
              {value}
            </span>
            <span className="h-3 rounded-[3px] bg-primary" style={{ width: value }} />
          </div>
        ))}
      </Card>
      <div className="grid grid-cols-3 gap-3 sm:grid-cols-6">
        {radii.map(([label, cls, use]) => (
          <div key={label} className="flex flex-col items-center gap-2">
            <span className={cn('size-[72px] border border-primary bg-primary-soft', cls)} />
            <span className="text-cap font-semibold tabular-nums">{label}</span>
            <span className="text-center text-cap text-muted-foreground">{use}</span>
          </div>
        ))}
      </div>
      <div className="grid grid-cols-1 gap-4 py-2 sm:grid-cols-3">
        {(
          [
            ['shadow-e1', t('Shadow 1: segmented controls')],
            ['shadow-e2', t('Shadow 2: menus')],
            ['shadow-e3', t('Shadow 3: dialogs')],
          ] as const
        ).map(([shadow, label]) => (
          <div
            key={shadow}
            className={cn('grid h-[88px] place-items-center rounded-xl bg-card', shadow)}
          >
            <span className="text-cap font-semibold">{label}</span>
          </div>
        ))}
      </div>
    </div>
  )
}

function IconGrid() {
  const entries = Object.entries(Icons as Record<string, IconComponent>).filter(([name]) =>
    name.endsWith('Icon'),
  )
  return (
    <Card className="grid grid-cols-[repeat(auto-fill,minmax(112px,1fr))] gap-1 p-4">
      {entries.map(([name, Icon]) => (
        <div key={name} className="flex flex-col items-center gap-2 px-1.5 py-3.5">
          <Icon size={24} />
          <span className="text-center text-cap text-muted-foreground">
            {name.replace(/Icon$/, '')}
          </span>
        </div>
      ))}
    </Card>
  )
}

interface NavIconRow {
  id: string
  label: (t: TFunction) => string
  Icon: (props: NavIcons.NavIconProps) => ReactNode
  canBeActive: boolean
  motion: (t: TFunction) => string
  slow?: boolean
}

const navIconList: NavIconRow[] = [
  {
    id: 'photos',
    label: (t) => t('Photos'),
    Icon: NavIcons.NavPhotosIcon,
    canBeActive: true,
    motion: (t) => t('Sun circle.k-sun rises and sets: translateY 0 → −2.5 (45%) → 0'),
  },
  {
    id: 'albums',
    label: (t) => t('Albums'),
    Icon: NavIcons.NavAlbumsIcon,
    canBeActive: true,
    motion: (t) =>
      t(
        'Back page .k-back lifts: translateY 0 → −2.5 (45%) → 0; cover .k-front 0 → −1 → 0, 40 ms later',
      ),
  },
  {
    id: 'search',
    label: (t) => t('Search'),
    Icon: NavIcons.NavSearchIcon,
    canBeActive: true,
    motion: (t) =>
      t(
        'Lens .k-lens leans in and back: translate 0 → (−1.6, −1.6) (40%) → (0.5, 0.5) (70%) → 0; the handle stays',
      ),
  },
  {
    id: 'me',
    label: (t) => t('Me'),
    Icon: NavIcons.NavMeIcon,
    canBeActive: true,
    motion: (t) => t('Head circle.k-head nods: translateY 0 → −1.8 (40%) → 0.4 (70%) → 0'),
  },
  {
    id: 'bell',
    label: (t) => t('Notifications (the bell at the top)'),
    Icon: NavIcons.NavBellIcon,
    canBeActive: true,
    slow: true,
    motion: (t) =>
      t(
        'Bell .k-bell swings about (12, 4.5): rotate 0 → 14° → −11° → 6° → −2° → 0 (20/45/70/85%); clapper .k-clap translateX 0 → 1.4 → −1.2 → 0.5 → 0 (25/50/75%)',
      ),
  },
  {
    id: 'overview',
    label: (t) => t('Overview'),
    Icon: NavIcons.NavOverviewIcon,
    canBeActive: true,
    motion: (t) =>
      t('Needle .k-needle sweeps about (12, 16.5): rotate 0 → −95° (40%) → 10° (75%) → 0'),
  },
  {
    id: 'accounts',
    label: (t) => t('iCloud accounts'),
    Icon: NavIcons.NavAccountsIcon,
    canBeActive: true,
    motion: (t) =>
      t(
        "The card's two lines .k-l1, .k-l2 write themselves: stroke-dasharray 14, stroke-dashoffset 14 → 0; the second 70 ms later",
      ),
  },
  {
    id: 'users',
    label: (t) => t('Users and access'),
    Icon: NavIcons.NavUsersIcon,
    canBeActive: true,
    motion: (t) =>
      t('The person behind .k-second steps out and back: translateX 0 → 2 (45%) → −0.4 (75%) → 0'),
  },
  {
    id: 'integrations',
    label: (t) => t('Integrations'),
    Icon: NavIcons.NavIntegrationsIcon,
    canBeActive: true,
    motion: (t) =>
      t(
        'Plug and pins g.k-plug push up: translateY 0 → −2.5 (40%) → 0.4 (70%) → 0; the cord stays',
      ),
  },
  {
    id: 'system',
    label: (t) => t('System settings'),
    Icon: NavIcons.NavSystemIcon,
    canBeActive: true,
    motion: (t) =>
      t('Rim and 8 teeth g.k-gear turn one tooth about (12, 12): rotate 0 → 45°; the centre stays'),
  },
  {
    id: 'audit',
    label: (t) => t('Audit log'),
    Icon: NavIcons.NavAuditIcon,
    canBeActive: true,
    motion: (t) =>
      t(
        'Three lines .k-l1 to .k-l3 write in turn: stroke-dasharray 14, stroke-dashoffset 14 → 0, 0/70/140 ms late; the dots stay',
      ),
  },
  {
    id: 'about',
    label: (t) => t('About and updates'),
    Icon: NavIcons.NavAboutIcon,
    canBeActive: true,
    slow: true,
    motion: (t) =>
      t("The mark's dial: tick .k-dial turns once about (12, 12): rotate 0 → 380° (70%) → 360°"),
  },
  {
    id: 'sign-out',
    label: (t) => t('Sign out'),
    Icon: NavIcons.NavSignOutIcon,
    canBeActive: false,
    motion: (t) => t('Arrow .k-exit steps out of the door: translateX 0 → −2.2 (45%) → 0'),
  },
]

function NavDemo({ dark, current }: { dark: boolean; current: string }) {
  const { t } = useDs()
  return (
    <nav
      aria-label={dark ? t('Dark (current: About and updates)') : t('Light (current: Photos)')}
      className={cn(
        'flex flex-col gap-0.5 rounded-xl border border-border bg-card p-4',
        dark && 'dark text-foreground',
      )}
    >
      {navIconList.map(({ id, label, Icon }, index) => (
        <div key={id} className="contents">
          {index === 5 ? <p className={navLabelClass}>{t('Administration')}</p> : null}
          <a
            href={`#nav-${id}`}
            onClick={(event) => event.preventDefault()}
            aria-current={id === current ? 'page' : undefined}
            className={navItemClass}
          >
            <Icon />
            {label(t)}
          </a>
        </div>
      ))}
    </nav>
  )
}

function NavIconTable() {
  const { t } = useDs()
  const [playing, setPlaying] = useState(0)
  return (
    <div className="flex flex-col gap-4">
      <div>
        <Button onClick={() => setPlaying((n) => n + 1)}>{t('Play all')}</Button>
      </div>
      <TableScroll
        label={t('The three states of each icon')}
        className="rounded-xl border border-border bg-card"
      >
        <Table className="min-w-[880px]">
          <thead>
            <tr>
              <Th>{t('Icon')}</Th>
              <Th>{t('Rest')}</Th>
              <Th>{t('Mid')}</Th>
              <Th>{t('Active')}</Th>
              <Th>{t('Moving parts and motion')}</Th>
              <Th numeric>{t('Time')}</Th>
            </tr>
          </thead>
          <tbody>
            {navIconList.map(({ id, label, Icon, canBeActive, motion, slow }) => (
              <Tr key={id}>
                <Td className="font-semibold">{label(t)}</Td>
                <Td>
                  <span className="grid h-14 w-[72px] place-items-center rounded-[10px] bg-muted">
                    <Icon key={playing} size={32} playing={playing > 0} />
                  </span>
                </Td>
                <Td>
                  <span className="grid h-14 w-[72px] place-items-center rounded-[10px] bg-muted">
                    <Icon size={32} className="is-mid" />
                  </span>
                </Td>
                <Td>
                  <span
                    className={cn(
                      'grid h-14 w-[72px] place-items-center rounded-[10px]',
                      canBeActive
                        ? 'bg-primary-soft text-primary-soft-foreground'
                        : 'bg-muted text-faint-foreground',
                    )}
                  >
                    {canBeActive ? <Icon size={32} active /> : <span className="text-cap">—</span>}
                  </span>
                </Td>
                <Td className="min-w-[280px] text-sm">{motion(t)}</Td>
                <Td numeric>{slow ? '520 ms' : '420 ms'}</Td>
              </Tr>
            ))}
          </tbody>
        </Table>
      </TableScroll>
    </div>
  )
}

function TabBarDemo() {
  const { t } = useDs()
  return (
    <nav
      aria-label={t('Tabs')}
      className="tabbar grid grid-cols-4 rounded-xl border border-border bg-card px-2 pb-2"
    >
      {[
        ['photos', NavIcons.NavPhotosIcon],
        ['albums', NavIcons.NavAlbumsIcon],
        ['search', NavIcons.NavSearchIcon],
        ['vault', NavIcons.NavVaultIcon],
      ].map(([key, Icon]) => {
        const I = Icon as (p: NavIcons.NavIconProps) => ReactNode
        const k = key as 'photos' | 'albums' | 'search' | 'vault'
        return (
          <a
            key={k}
            href={`#tab-${k}`}
            onClick={(event) => event.preventDefault()}
            aria-current={k === 'photos' ? 'page' : undefined}
            className="ni-host relative flex h-14 flex-col items-center justify-center gap-0.5 text-[12px] font-medium text-faint-foreground aria-[current=page]:font-semibold aria-[current=page]:text-primary"
          >
            <I size={24} />
            {navLabel(t, k)}
            {k === 'vault' ? (
              <Count
                aria-hidden="true"
                data-count="2"
                className="absolute top-1 left-[calc(50%+6px)] h-[18px] min-w-[18px] text-[11px] before:content-[attr(data-count)]"
              />
            ) : null}
          </a>
        )
      })}
    </nav>
  )
}

function Components() {
  const { t } = useDs()
  const [schedule, setSchedule] = useState('daily')
  const [otp, setOtp] = useState('481')
  const [auto, setAuto] = useState(true)
  const [previews, setPreviews] = useState(false)
  const [video, setVideo] = useState(true)
  const [shots, setShots] = useState(false)
  const [download, setDownload] = useState('original')
  const [size, setSize] = useState('m')
  const [chip, setChip] = useState(true)
  const [confirm, setConfirm] = useState(false)
  const tones: [Tone, string][] = [
    ['ok', t('OK')],
    ['sync', t('Syncing')],
    ['warn', t('Needs sign-in')],
    ['err', t('Error')],
    ['off', t('Disabled')],
  ]
  // Sample people, as in the designs.
  const names = [t('Ming'), t('Meiling'), t('Hua'), t('Qiang')]
  const upgradeSteps = [
    t('Download the new version'),
    t('Back up the database'),
    t('Stop the service'),
    t('Start the new version'),
    t('Check it works'),
  ]
  const upgradeDetails = [
    t('206 MB in 38 seconds'),
    t('Saved as icloud-vault-1.3.2.db (12 MB)'),
    t('Syncing paused at a safe point; it resumes after the upgrade'),
    t('Waiting for the new version, 24 seconds so far'),
    undefined,
  ]
  const freeSteps = [
    t('Choose photos'),
    t('See what will happen'),
    t('Type the count'),
    t('Enter your password'),
    t('Run'),
  ]
  return (
    <div className="grid grid-cols-1 gap-8 lg:grid-cols-2">
      <Panel title={t('Button')}>
        <div className="flex flex-wrap items-center gap-2.5">
          <Button variant="primary">{t('Upgrade to 1.4.0')}</Button>
          <Button>{t('Sync now')}</Button>
          <Button variant="ghost">{t('Remind me later')}</Button>
          <Button variant="danger">{t('Remove account')}</Button>
          <Button variant="primary" disabled>
            {t('Verify')}
          </Button>
        </div>
        <div className="flex flex-wrap items-center gap-2.5">
          <Button variant="primary" size="sm">
            sm 32
          </Button>
          <Button variant="primary">default 40</Button>
          <Button variant="primary" size="lg">
            lg 48
          </Button>
          <Button size="icon" aria-label={t('Download')}>
            <Icons.DownloadIcon />
          </Button>
          <Button variant="ghost" size="icon" aria-label={t('More actions')}>
            <Icons.MoreIcon />
          </Button>
          <Button variant="danger-ghost">{t('Sign out')}</Button>
        </div>
        <div className="flex flex-wrap items-center gap-2.5">
          <Button variant="soft">{t('Remind me later')}</Button>
          <Button variant="link">{t('Release notes')}</Button>
          <Button size="icon-sm" aria-label={t('Download')}>
            <Icons.DownloadIcon size={16} />
          </Button>
          <Button size="icon-lg" aria-label={t('Download')}>
            <Icons.DownloadIcon />
          </Button>
          <Button variant="ghost" size="touch" aria-label={t('More actions')}>
            <Icons.MoreIcon />
          </Button>
          <span className="inline-flex rounded-xl bg-[linear-gradient(160deg,#2b1d24,#46302f)] p-3">
            <Button variant="glass-thin" size="sm">
              {t('Over a photo')}
            </Button>
          </span>
        </div>
        <p className="text-cap text-muted-foreground">
          {t(
            'One primary button per screen; a button says what happens, and a flow keeps the same name throughout.',
          )}
        </p>
      </Panel>

      <Panel title={t('Input, Select')}>
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <Field label={t('Display name')} hint={t('The name other people see')}>
            <Input defaultValue={t('Ming Wang')} />
          </Field>
          <Field label={t('HTTPS port')} error={t('Another program already uses 9443')}>
            <Input defaultValue="9443" className="tabular-nums" />
          </Field>
          <Field label={t('Certificate file')}>
            <div className="flex items-stretch">
              <Input
                defaultValue="/data/tls/fullchain.pem"
                className="rounded-r-none mono md:rounded-r-none"
              />
              <Button className="h-auto rounded-l-none border-l-0 bg-muted">
                {t('Choose file')}
              </Button>
            </div>
          </Field>
          <Field label={t('Schedule')}>
            <Select
              value={schedule}
              onValueChange={setSchedule}
              options={[
                { value: 'daily', label: t('Once a day') },
                { value: 'weekly', label: t('Once a week') },
                { value: 'manual', label: t('Manual only') },
              ]}
            />
          </Field>
          <Field label={t('Password')}>
            <PasswordInput defaultValue="correct horse battery" />
          </Field>
          <Field label={t('Large field')}>
            <Input size="lg" placeholder={t('48 high at every width')} />
          </Field>
          <Field label={t('Unavailable field')} hint={t('Disabled')}>
            <Input disabled defaultValue={t('Ming Wang')} />
          </Field>
          <Field label={t('Unavailable choice')}>
            <Select
              disabled
              value="daily"
              onValueChange={() => undefined}
              options={[{ value: 'daily', label: t('Once a day') }]}
            />
          </Field>
        </div>
        <div className="flex flex-col gap-1.5">
          <span id="ds-otp" className="text-[14px] leading-5 font-semibold">
            {t('Verification code')}
          </span>
          <OtpInput value={otp} onChange={setOtp} labelledBy="ds-otp" className="max-w-[360px]" />
        </div>
      </Panel>

      <Panel title={t('Switch, Checkbox, Radio, ToggleGroup')}>
        <div className="flex flex-wrap items-center gap-6">
          <label className="flex items-center gap-2.5">
            <Switch
              checked={auto}
              onCheckedChange={setAuto}
              aria-label={t('Check automatically')}
            />
            {t('Check automatically')}
          </label>
          <label className="flex items-center gap-2.5">
            <Switch
              checked={previews}
              onCheckedChange={setPreviews}
              aria-label={t('Include previews')}
            />
            {t('Include previews')}
          </label>
          <CheckboxLabel checked={video} onChange={(e) => setVideo(e.target.checked)}>
            {t('Videos')}
          </CheckboxLabel>
          <CheckboxLabel checked={shots} onChange={(e) => setShots(e.target.checked)}>
            {t('Screenshots')}
          </CheckboxLabel>
        </div>
        <div
          className="grid grid-cols-1 gap-2.5 sm:grid-cols-2"
          role="radiogroup"
          aria-label={t('Download')}
        >
          <RadioCard
            name="ds-download"
            checked={download === 'original'}
            onChange={() => setDownload('original')}
            title={t('Originals')}
            description={t('HEIC, RAW, MOV')}
          />
          <RadioCard
            name="ds-download"
            checked={download === 'web'}
            onChange={() => setDownload('web')}
            title={t('Web versions')}
            description={t('JPEG and MP4')}
          />
        </div>
        <div className="flex flex-wrap items-center gap-3">
          <SegmentedControl
            aria-label={t('Tile size')}
            value={size}
            onValueChange={setSize}
            options={[
              { value: 's', label: t('S') },
              { value: 'm', label: t('M') },
              { value: 'l', label: t('L') },
            ]}
          />
          <Chip pressed={chip} onClick={() => setChip((v) => !v)}>
            {t('All')}
          </Chip>
          <Chip pressed={false} withAvatar>
            <Avatar size="sm" name={t('M')} colorIndex={1} />
            {t("Meiling's iCloud")}
          </Chip>
          <Chip>
            <span aria-hidden="true">{t('Photos, videos')}</span>
            <span className="sr-only">
              {t('{condition}, remove this condition', { condition: t('Photos, videos') })}
            </span>
            <Icons.CloseIcon />
          </Chip>
          <Checkbox aria-label={t('Videos')} defaultChecked />
        </div>
        <div className="flex flex-wrap items-center gap-x-5 gap-y-3">
          <label className="flex items-center gap-2.5 text-muted-foreground">
            <Switch disabled checked aria-label={t('Unavailable switch')} />
            {t('Unavailable switch')}
          </label>
          <CheckboxLabel disabled defaultChecked>
            {t('Unavailable checkbox')}
          </CheckboxLabel>
        </div>
      </Panel>

      <Panel title={t('Tabs, sidebar, tab bar')}>
        <Tabs defaultValue="overview">
          <TabsList aria-label={t('Tabs, sidebar, tab bar')}>
            <TabsTrigger value="overview">{t('Overview')}</TabsTrigger>
            <TabsTrigger value="history">{t('Sync history')}</TabsTrigger>
            <TabsTrigger value="viewers">{t('Who can see')}</TabsTrigger>
          </TabsList>
          <TabsContent value="overview" className="text-sm text-muted-foreground">
            {t("The tab's content.")}
          </TabsContent>
          <TabsContent value="history" className="text-sm text-muted-foreground">
            {t('Sync history')}
          </TabsContent>
          <TabsContent value="viewers" className="text-sm text-muted-foreground">
            {t('Who can see')}
          </TabsContent>
        </Tabs>
        <div className="grid grid-cols-1 items-start gap-5 sm:grid-cols-[220px_minmax(0,1fr)]">
          <nav aria-label={t('Tabs, sidebar, tab bar')} className="flex flex-col gap-0.5">
            <a
              href="#ds-1"
              onClick={(e) => e.preventDefault()}
              aria-current="page"
              className={navItemClass}
            >
              <NavIcons.NavOverviewIcon />
              {t('Overview')}
            </a>
            <a href="#ds-2" onClick={(e) => e.preventDefault()} className={navItemClass}>
              <NavIcons.NavAccountsIcon />
              {t('iCloud accounts')}
              <Count className="ml-auto">2</Count>
            </a>
            <a href="#ds-3" onClick={(e) => e.preventDefault()} className={navItemClass}>
              <NavIcons.NavAboutIcon />
              {t('About and updates')}
              <span className="ml-auto inline-block size-2 rounded-full bg-primary" />
            </a>
          </nav>
          <TabBarDemo />
        </div>
      </Panel>

      <Panel title={t('Badge, status, progress, avatar')}>
        <div className="flex flex-wrap items-center gap-2">
          {(['ok', 'syncing', 'needs_reauth', 'error', 'disabled'] as const).map((status) => (
            <StatusPill key={status} status={status} />
          ))}
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {tones.map(([tone, label]) => (
            <Pill key={tone} tone={tone} size="lg">
              {label}
            </Pill>
          ))}
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Badge variant="solid">{t('Super administrator')}</Badge>
          <Badge variant="brand">{t('Administrator')}</Badge>
          <Badge>{t('User')}</Badge>
          <Badge className="mono">catalog:read</Badge>
          <Count>3</Count>
          <Count variant="soft">12</Count>
        </div>
        <div className="flex max-w-[420px] flex-col gap-2">
          <Progress value={40} tone="sync" label={t('Sync now')} />
          <Progress value={100} label={t('Verify')} />
          <Progress value={62} tone="warn" size="lg" />
        </div>
        <div className="flex items-center gap-4">
          <AvatarStack>
            {names.map((name, index) => (
              <Avatar key={name} name={name} colorIndex={index as AvatarColor} />
            ))}
          </AvatarStack>
          <Avatar size="lg" name={names[1] ?? 'M'} colorIndex={1} />
          <Avatar size="sm" name={names[2] ?? 'H'} colorIndex={2} />
        </div>
      </Panel>

      <Panel title={t('Table')}>
        <TableScroll
          label={t('Sync history')}
          className="hidden rounded-[10px] border border-border sm:block"
        >
          <Table>
            <thead>
              <tr>
                <Th>{t('Started')}</Th>
                <Th>{t('Result')}</Th>
                <Th numeric>{t('Added')}</Th>
                <Th numeric>{t('Failed')}</Th>
              </tr>
            </thead>
            <tbody>
              <Tr>
                <Td className="tabular-nums">{t('Today 03:00')}</Td>
                <Td>
                  <Pill tone="ok">{t('Succeeded')}</Pill>
                </Td>
                <Td numeric>24</Td>
                <Td numeric>0</Td>
              </Tr>
              <Tr selected>
                <Td className="tabular-nums">{t('Nov 21, 03:00')}</Td>
                <Td>
                  <Pill tone="warn">{t('Partly failed')}</Pill>
                </Td>
                <Td numeric>41</Td>
                <Td numeric className="font-semibold text-st-err">
                  2
                </Td>
              </Tr>
            </tbody>
          </Table>
        </TableScroll>
        <CardList className="sm:hidden">
          <CardListItem
            title={t('Today 03:00')}
            aside={<Pill tone="ok">{t('Succeeded')}</Pill>}
            fields={[
              { label: t('Added'), value: '24' },
              { label: t('Failed'), value: '0' },
            ]}
          />
          <CardListItem
            title={t('Nov 21, 03:00')}
            aside={<Pill tone="warn">{t('Partly failed')}</Pill>}
            fields={[
              { label: t('Added'), value: '41' },
              { label: t('Failed'), value: <span className="font-semibold text-st-err">2</span> },
            ]}
          />
        </CardList>
        <p className="text-cap text-muted-foreground">
          {t('On phones this becomes a card list; numbers right-aligned in tabular figures.')}
        </p>
      </Panel>

      <Panel title={t('Alert, Toast, Tooltip')}>
        <Alert tone="info" icon={<Icons.SyncIcon />}>
          <p>{t("Hua's iCloud is running its first sync; photos will appear as they arrive.")}</p>
        </Alert>
        <Alert tone="warn">
          <p>{t("Meiling's iCloud needs sign-in; syncing is paused.")}</p>
        </Alert>
        <Alert tone="err">
          <p>
            {t(
              'Not applied: another program uses HTTPS port 9443. Choose another port and try again.',
            )}
          </p>
        </Alert>
        <Alert tone="ok">
          <p>{t('The new settings are applied.')}</p>
        </Alert>
        <Alert tone="neutral">
          <p>{t('Reloading the page during an upgrade is fine.')}</p>
        </Alert>
        <div className="flex w-fit items-center gap-3 rounded-xl bg-foreground py-3 pr-3.5 pl-4 text-[14px] leading-5 text-background shadow-e3">
          <Icons.CheckIcon />
          <span>{t('Preparing the download: 12 items, about 486 MB')}</span>
          <Button
            variant="ghost"
            size="sm"
            className="text-background hover:not-disabled:bg-background/12"
          >
            {t('View')}
          </Button>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button
            size="sm"
            onClick={() =>
              toast({
                title: t('Preparing the download: 12 items, about 486 MB'),
                action: { label: t('View'), altText: t('View'), onClick: () => undefined },
              })
            }
          >
            {t('Show a toast')}
          </Button>
          <Tooltip content={t('A hint shown on hover or focus')}>
            <Button size="sm" variant="ghost">
              {t('Hint')}
            </Button>
          </Tooltip>
        </div>
      </Panel>

      <Panel title={t('Dialog, Sheet, menu')} className="bg-muted">
        <div
          role="group"
          aria-label={t("Remove “Ming's old iCloud”?")}
          className="flex max-w-[460px] flex-col rounded-2xl border border-border bg-popover shadow-e3"
        >
          <div className="flex flex-col gap-1.5 px-[22px] pt-5 pb-2">
            <p className="text-lg">{t("Remove “Ming's old iCloud”?")}</p>
            <p className="text-sm text-muted-foreground">
              {t(
                "Its photos won't show on the website any more, but the 2,104 files in the backup folder stay, and iCloud is not affected. This is recorded in the audit log.",
              )}
            </p>
          </div>
          <div className="flex justify-end gap-2 px-[22px] pt-3.5 pb-[18px]">
            <Button variant="ghost">{t('Cancel')}</Button>
            <Button variant="danger">{t('Remove account')}</Button>
          </div>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button size="sm" onClick={() => setConfirm(true)}>
            {t('Open the confirmation')}
          </Button>
          <Sheet>
            <SheetTrigger asChild>
              <Button size="sm">{t('Open a bottom sheet')}</Button>
            </SheetTrigger>
            <SheetContent>
              <div className="flex flex-col gap-2 px-5 pt-4 pb-4">
                <SheetTitle className="text-lg">{t('Filters')}</SheetTitle>
                <SheetDescription className="text-sm text-muted-foreground">
                  {t('On phones the info panel and filters use a bottom sheet.')}
                </SheetDescription>
              </div>
            </SheetContent>
          </Sheet>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button size="sm">
                <Icons.DownloadIcon size={16} />
                {t('Open a menu')}
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent>
              <DropdownMenuItem>{t('Web version (JPEG)')}</DropdownMenuItem>
              <DropdownMenuItem>{t('Original')}</DropdownMenuItem>
              <DropdownMenuItem>{t('With the Live Photo video')}</DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
        <ConfirmDialog
          open={confirm}
          onOpenChange={setConfirm}
          title={t("Remove “Ming's old iCloud”?")}
          description={t(
            "Its photos won't show on the website any more, but the 2,104 files in the backup folder stay, and iCloud is not affected. This is recorded in the audit log.",
          )}
          confirmLabel={t('Remove account')}
          onConfirm={() => {
            setConfirm(false)
            toast({ title: t("Removed “Ming's old iCloud”") })
          }}
        />
      </Panel>

      <Panel title={t('Empty, error, loading')}>
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <EmptyState icon={<Icons.AlbumIcon />} title={t('No albums yet')}>
            {t('Create albums in iCloud; they show up here after the next sync.')}
          </EmptyState>
          <ErrorState
            title={t('This account has Advanced Data Protection on')}
            details={t('ADP_ENABLED: the account has Advanced Data Protection turned on')}
            action={<Button size="sm">{t('Try again')}</Button>}
          >
            {t(
              "The website can't reach its photos. Turn it off in the iPhone's settings and try again.",
            )}
          </ErrorState>
        </div>
        <div className="flex flex-col gap-2" aria-hidden="true">
          <Skeleton className="h-5 w-1/3" />
          <Skeleton className="h-4 w-2/3" />
          <Skeleton className="h-24" />
        </div>
      </Panel>

      <Panel title={t('Version comparison')} className="lg:col-span-2">
        <Card className="overflow-hidden">
          <VersionCompare
            current="1.3.2"
            currentNote={t('Built on Nov 2, 2026')}
            next="1.4.0"
            nextNote={t(
              'Released Nov 20: group by place, filter by camera and lens, shared library duplicates fixed',
            )}
            channel={t('Stable')}
          />
        </Card>
        <div className="max-w-[390px]">
          <VersionCompare
            compact
            current="1.3.2"
            next="1.4.0"
            nextNote={t('Released Nov 20, stable')}
          />
        </div>
      </Panel>

      <Panel title={t('Steps')} className="lg:col-span-2">
        <StepBar
          label={t('Upgrade steps')}
          current={1}
          minWidth={150}
          steps={freeSteps.map((label) => ({ label }))}
        />
        <StepList
          label={t('Upgrade steps')}
          current={3}
          steps={upgradeSteps.map((label, index) => ({ label, detail: upgradeDetails[index] }))}
          className="max-w-[640px]"
        />
        <StepList
          label={t('Upgrade steps')}
          current={0}
          steps={upgradeSteps.map((label, index) => ({
            label,
            detail: index === 0 ? '128 / 206 MB' : undefined,
            progress: index === 0 ? 62 : undefined,
          }))}
          className="max-w-[640px]"
        />
      </Panel>
    </div>
  )
}

/** The list item styles of the settings space (this page's demos). */
const navItemClass = cn(
  'ni-host flex h-10 items-center gap-3 rounded-xl px-3 text-[14.5px] font-medium whitespace-nowrap text-foreground',
  'hover:bg-muted',
  'aria-[current=page]:bg-primary-soft aria-[current=page]:font-semibold aria-[current=page]:text-primary-soft-foreground',
)
const navLabelClass = 'mt-4 mb-1 px-3 text-[12.5px] font-semibold text-muted-foreground'

export function Component() {
  const { t, i18n: instance } = useDs()
  usePageTitle(t('Design system'))
  const theme = useThemePreference()
  const setTheme = useSetTheme()
  const setLanguage = useSetLanguage()
  const sections = [
    ['tokens', t('Colour')],
    ['status', t('iCloud account states')],
    ['type', t('Type')],
    ['space', t('Spacing, radii, elevation')],
    ['icons', t('Icons')],
    ['navIcons', t('Navigation icons and motion')],
    ['mark', t('Mark')],
    ['components', t('Components')],
  ] as const
  return (
    <main
      id="main"
      className="mx-auto flex w-full max-w-[1440px] flex-col gap-14 px-4 py-10 md:px-[72px] md:py-16"
    >
      <header className="flex flex-wrap items-end gap-8">
        <div className="flex-[1_1_600px]">
          <h1 className="text-display">{t('Design system')}</h1>
          <p className="max-w-[720px] text-body text-muted-foreground">
            {t(
              'Tokens, icons and components of Vault for iCloud, drawn with the real components to check against the designs. Development builds only.',
            )}
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-3">
          <SegmentedControl<ThemePreference>
            aria-label={t('Appearance')}
            value={theme}
            onValueChange={setTheme}
            options={[
              { value: 'system', label: t('System') },
              { value: 'light', label: t('Light') },
              { value: 'dark', label: t('Dark') },
            ]}
          />
          <SegmentedControl
            aria-label={t('Language')}
            value={instance.language}
            onValueChange={(value) => setLanguage(value)}
            options={languages.map((language) => ({
              value: language,
              label: <span lang={language}>{nativeName(language)}</span>,
            }))}
          />
        </div>
      </header>
      <nav aria-label={t('Contents')} className="flex flex-wrap gap-2">
        {sections.map(([id, label]) => (
          <Chip key={id} onClick={() => document.getElementById(id)?.scrollIntoView()}>
            {label}
          </Chip>
        ))}
      </nav>
      <Section id="tokens" title={t('Colour')}>
        <Colours />
        <ContrastTable />
      </Section>
      <Section id="status" title={t('iCloud account states')}>
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
          <StatusRow dark={false} />
          <StatusRow dark />
        </div>
      </Section>
      <div className="grid grid-cols-1 gap-12 xl:grid-cols-2">
        <Section id="type" title={t('Type')}>
          <TypeScale />
        </Section>
        <Section id="space" title={t('Spacing, radii, elevation')}>
          <SpaceRadiiShadows />
        </Section>
      </div>
      <Section id="icons" title={t('Icons')}>
        <IconGrid />
      </Section>
      <Section
        id="navIcons"
        title={t('Navigation icons and motion')}
        lead={t(
          'Hover a row, or tab to it, to play its motion once; Play all plays each icon once. Nothing plays under reduced motion.',
        )}
      >
        <div className="grid grid-cols-1 gap-6 lg:grid-cols-2">
          <NavDemo dark={false} current="photos" />
          <NavDemo dark current="about" />
        </div>
        <NavIconTable />
      </Section>
      <Section id="mark" title={t('Mark')}>
        <div className="flex flex-wrap items-center gap-4">
          <Card className="flex items-center gap-3.5 px-[22px] py-[18px]">
            <ProductMark size={48} label={productName} />
            <span className="text-lg">{productName}</span>
          </Card>
          <Card className="dark flex items-center gap-3.5 bg-card px-[22px] py-[18px] text-foreground">
            <ProductMark size={48} />
            <span className="text-lg">{productName}</span>
          </Card>
          <Card className="flex items-center gap-3.5 px-[22px] py-[18px]">
            <ProductMark
              size={88}
              busy
              label={t('The dial turning during an upgrade (the only continuous animation)')}
            />
            <span className="max-w-[240px] text-cap text-muted-foreground">
              {t('The dial turning during an upgrade (the only continuous animation)')}
            </span>
          </Card>
        </div>
      </Section>
      <Section id="components" title={t('Components')}>
        <Components />
      </Section>
    </main>
  )
}
