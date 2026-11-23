/**
 * The design-system page (development and e2e builds only): every token,
 * icon and component state, drawn with the real components, for reviewing
 * them against the designs in light and dark.
 */
import './design-system.css'

import { useState, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import type { ThemePreference } from '@/api/types'
import { useSetLanguage, useSetTheme } from '@/app/preferences'
import * as Icons from '@/components/icons/icons'
import type { IconComponent } from '@/components/icons/icon'
import * as NavIcons from '@/components/icons/nav-icons'
import { ProductMark } from '@/components/icons/product-mark'
import { navItemClass, navLabelClass } from '@/components/shell/sidebar'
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
import i18n, { languages, resources } from '@/i18n'
import enDs from '@/i18n/locales/en.design-system.json'
import zhDs from '@/i18n/locales/zh-TW.design-system.json'
import { contrastRatio } from '@/lib/contrast'
import { useThemePreference } from '@/lib/theme'
import { cn } from '@/lib/utils'

i18n.addResourceBundle('zh-TW', 'ds', zhDs, true, true)
i18n.addResourceBundle('en', 'ds', enDs, true, true)

/** The page's own strings live in the `ds` namespace, loaded only here. */
function useDs() {
  const { t, i18n: instance } = useTranslation()
  const bundle = instance.language === 'en' ? enDs : zhDs
  const d = (key: string, options?: Record<string, unknown>) =>
    (t as unknown as (k: string, o?: object) => string)(key, { ns: 'ds', ...options })
  return { t, d, bundle, i18n: instance }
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
  const { d } = useDs()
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
            <span className="text-cap">{d(`roles.${name}`)}</span>
          </span>
        </Card>
      ))}
    </div>
  )
}

function ContrastTable() {
  const { d } = useDs()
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
            {d('contrast', { ratio: ratio(light, a, b) })} ·{' '}
            {d('contrast', { ratio: ratio(dark, a, b) })}
          </span>
        </li>
      ))}
    </ul>
  )
}

function StatusRow({ dark }: { dark: boolean }) {
  const { d } = useDs()
  return (
    <Card className={cn('flex flex-col gap-3.5 px-6 py-5', dark && 'dark bg-card text-foreground')}>
      <p className="text-sm font-semibold">{dark ? d('dark') : d('light')}</p>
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
  const { d } = useDs()
  const rows: [string, string, string][] = [
    ['display 32/40', 'text-display', d('typeSamples.display')],
    ['xl 26/34', 'text-xl', d('typeSamples.xl')],
    ['lg 20/28', 'text-lg', d('typeSamples.lg')],
    ['md 17/26', 'text-md', d('typeSamples.md')],
    ['body 15/24', 'text-body', d('typeSamples.body')],
    ['sm 14/22', 'text-sm', d('typeSamples.sm')],
    ['cap 13/20', 'text-cap text-muted-foreground', d('typeSamples.cap')],
    ['micro 12/16', 'text-micro tabular-nums', d('typeSamples.micro')],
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
  const { d } = useDs()
  const radii: [string, string, string][] = [
    ['4', 'rounded-photo', d('radii.photo')],
    ['8', 'rounded-lg', d('radii.control')],
    ['12', 'rounded-xl', d('radii.card')],
    ['16', 'rounded-2xl', d('radii.dialog')],
    ['20', 'rounded-t-[20px]', d('radii.sheet')],
    [d('radii.full'), 'rounded-full', d('radii.pill')],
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
        {(['e1', 'e2', 'e3'] as const).map((level) => (
          <div
            key={level}
            className={cn('grid h-[88px] place-items-center rounded-xl bg-card', `shadow-${level}`)}
          >
            <span className="text-cap font-semibold">{d(`shadows.${level}`)}</span>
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

const navIconList: [string, (props: NavIcons.NavIconProps) => ReactNode, boolean][] = [
  ['nav.photos', NavIcons.NavPhotosIcon, true],
  ['nav.albums', NavIcons.NavAlbumsIcon, true],
  ['nav.search', NavIcons.NavSearchIcon, true],
  ['nav.me', NavIcons.NavMeIcon, true],
  ['ds:notificationsDemo', NavIcons.NavBellIcon, true],
  ['nav.overview', NavIcons.NavOverviewIcon, true],
  ['nav.accounts', NavIcons.NavAccountsIcon, true],
  ['nav.users', NavIcons.NavUsersIcon, true],
  ['nav.integrations', NavIcons.NavIntegrationsIcon, true],
  ['nav.system', NavIcons.NavSystemIcon, true],
  ['nav.audit', NavIcons.NavAuditIcon, true],
  ['nav.about', NavIcons.NavAboutIcon, true],
  ['nav.signOut', NavIcons.NavSignOutIcon, false],
]

function NavDemo({ dark, current }: { dark: boolean; current: string }) {
  const { t, d } = useDs()
  const label = (key: string) =>
    key.startsWith('ds:') ? d(key.slice(3)) : (t as unknown as (k: string) => string)(key)
  return (
    <nav
      aria-label={dark ? d('demoDark') : d('demoLight')}
      className={cn(
        'flex flex-col gap-0.5 rounded-xl border border-border bg-card p-4',
        dark && 'dark text-foreground',
      )}
    >
      {navIconList.map(([key, Icon], index) => (
        <div key={key} className="contents">
          {index === 5 ? <p className={navLabelClass}>{t('nav.admin')}</p> : null}
          <a
            href={`#nav-${key}`}
            onClick={(event) => event.preventDefault()}
            aria-current={key === current ? 'page' : undefined}
            className={navItemClass}
          >
            <Icon />
            {label(key)}
          </a>
        </div>
      ))}
    </nav>
  )
}

function NavIconTable() {
  const { t, d, bundle } = useDs()
  const [playing, setPlaying] = useState(0)
  const label = (key: string) =>
    key.startsWith('ds:') ? d(key.slice(3)) : (t as unknown as (k: string) => string)(key)
  return (
    <div className="flex flex-col gap-4">
      <div>
        <Button onClick={() => setPlaying((n) => n + 1)}>{d('playAll')}</Button>
      </div>
      <TableScroll label={d('navIconTable')} className="rounded-xl border border-border bg-card">
        <Table className="min-w-[880px]">
          <thead>
            <tr>
              <Th>{d('icon')}</Th>
              <Th>{d('rest')}</Th>
              <Th>{d('mid')}</Th>
              <Th>{d('active')}</Th>
              <Th>{d('motionHead')}</Th>
              <Th numeric>{d('timeHead')}</Th>
            </tr>
          </thead>
          <tbody>
            {navIconList.map(([key, Icon, canBeActive], index) => (
              <Tr key={key}>
                <Td className="font-semibold">{label(key)}</Td>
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
                <Td className="min-w-[280px] text-sm">{bundle.motion[index]}</Td>
                <Td numeric>
                  {key === 'nav.about' || key === 'ds:notificationsDemo' ? '520 ms' : '420 ms'}
                </Td>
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
      aria-label={t('nav.tabs')}
      className="tabbar grid grid-cols-4 rounded-xl border border-border bg-card px-2 pb-2"
    >
      {[
        ['photos', NavIcons.NavPhotosIcon],
        ['albums', NavIcons.NavAlbumsIcon],
        ['search', NavIcons.NavSearchIcon],
        ['me', NavIcons.NavMeIcon],
      ].map(([key, Icon]) => {
        const I = Icon as (p: NavIcons.NavIconProps) => ReactNode
        const k = key as 'photos' | 'albums' | 'search' | 'me'
        return (
          <a
            key={k}
            href={`#tab-${k}`}
            onClick={(event) => event.preventDefault()}
            aria-current={k === 'photos' ? 'page' : undefined}
            aria-label={k === 'me' ? t('nav.meWithCount', { count: 2 }) : undefined}
            className="relative flex h-14 flex-col items-center justify-center gap-0.5 text-[12px] font-medium text-faint-foreground aria-[current=page]:font-semibold aria-[current=page]:text-primary"
          >
            <I size={24} />
            {t(`nav.${k}`)}
            {k === 'me' ? (
              <Count
                aria-hidden="true"
                className="absolute top-1 left-[calc(50%+6px)] h-[18px] min-w-[18px] text-[11px]"
              >
                2
              </Count>
            ) : null}
          </a>
        )
      })}
    </nav>
  )
}

function Components() {
  const { t, bundle } = useDs()
  const c = bundle.c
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
    ['ok', t('status.ok')],
    ['sync', t('status.syncing')],
    ['warn', t('status.needs_reauth')],
    ['err', t('status.error')],
    ['off', t('status.disabled')],
  ]
  const names = c.names
  return (
    <div className="grid grid-cols-1 gap-8 lg:grid-cols-2">
      <Panel title={c.buttons}>
        <div className="flex flex-wrap items-center gap-2.5">
          <Button variant="primary">{c.upgrade}</Button>
          <Button>{c.syncNow}</Button>
          <Button variant="ghost">{c.later}</Button>
          <Button variant="danger">{c.removeAccount}</Button>
          <Button variant="primary" disabled>
            {c.verify}
          </Button>
        </div>
        <div className="flex flex-wrap items-center gap-2.5">
          <Button variant="primary" size="sm">
            {c.sm}
          </Button>
          <Button variant="primary">{c.default}</Button>
          <Button variant="primary" size="lg">
            {c.lg}
          </Button>
          <Button size="icon" aria-label={c.download}>
            <Icons.DownloadIcon />
          </Button>
          <Button variant="ghost" size="icon" aria-label={c.more}>
            <Icons.MoreIcon />
          </Button>
          <Button variant="danger-ghost">{t('nav.signOut')}</Button>
        </div>
        <p className="text-cap text-muted-foreground">{c.buttonNote}</p>
      </Panel>

      <Panel title={c.inputs}>
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <Field label={c.displayName} hint={c.displayNameHint}>
            <Input defaultValue={c.displayNameValue} />
          </Field>
          <Field label={c.httpsPort} error={c.portError}>
            <Input defaultValue="9443" className="tabular-nums" />
          </Field>
          <Field label={c.certificate}>
            <div className="flex items-stretch">
              <Input
                defaultValue="/data/tls/fullchain.pem"
                className="rounded-r-none mono md:rounded-r-none"
              />
              <Button className="h-auto rounded-l-none border-l-0 bg-muted">{c.chooseFile}</Button>
            </div>
          </Field>
          <Field label={c.schedule}>
            <Select
              value={schedule}
              onValueChange={setSchedule}
              options={[
                { value: 'daily', label: c.daily },
                { value: 'weekly', label: c.weekly },
                { value: 'manual', label: c.manual },
              ]}
            />
          </Field>
          <Field label={c.password}>
            <PasswordInput defaultValue="correct horse battery" />
          </Field>
        </div>
        <div className="flex flex-col gap-1.5">
          <span id="ds-otp" className="text-[14px] leading-5 font-semibold">
            {c.code}
          </span>
          <OtpInput value={otp} onChange={setOtp} labelledBy="ds-otp" className="max-w-[360px]" />
        </div>
      </Panel>

      <Panel title={c.selection}>
        <div className="flex flex-wrap items-center gap-6">
          <label className="flex items-center gap-2.5">
            <Switch checked={auto} onCheckedChange={setAuto} aria-label={c.autoCheck} />
            {c.autoCheck}
          </label>
          <label className="flex items-center gap-2.5">
            <Switch checked={previews} onCheckedChange={setPreviews} aria-label={c.previews} />
            {c.previews}
          </label>
          <CheckboxLabel checked={video} onChange={(e) => setVideo(e.target.checked)}>
            {c.video}
          </CheckboxLabel>
          <CheckboxLabel checked={shots} onChange={(e) => setShots(e.target.checked)}>
            {c.screenshots}
          </CheckboxLabel>
        </div>
        <div
          className="grid grid-cols-1 gap-2.5 sm:grid-cols-2"
          role="radiogroup"
          aria-label={c.download}
        >
          <RadioCard
            name="ds-download"
            checked={download === 'original'}
            onChange={() => setDownload('original')}
            title={c.original}
            description={c.originalNote}
          />
          <RadioCard
            name="ds-download"
            checked={download === 'web'}
            onChange={() => setDownload('web')}
            title={c.web}
            description={c.webNote}
          />
        </div>
        <div className="flex flex-wrap items-center gap-3">
          <SegmentedControl
            aria-label={c.tileSize}
            value={size}
            onValueChange={setSize}
            options={[
              { value: 's', label: c.small },
              { value: 'm', label: c.medium },
              { value: 'l', label: c.large },
            ]}
          />
          <Chip pressed={chip} onClick={() => setChip((v) => !v)}>
            {c.all}
          </Chip>
          <Chip pressed={false} withAvatar>
            <Avatar size="sm" name={c.meilingInitial} colorIndex={1} />
            {c.meiling}
          </Chip>
          <Chip>
            {c.filterChip}
            <span className="sr-only">{c.removeFilter}</span>
            <Icons.CloseIcon />
          </Chip>
          <Checkbox aria-label={c.video} defaultChecked />
        </div>
      </Panel>

      <Panel title={c.navigation}>
        <Tabs defaultValue="overview">
          <TabsList aria-label={c.navigation}>
            <TabsTrigger value="overview">{c.tabOverview}</TabsTrigger>
            <TabsTrigger value="history">{c.tabHistory}</TabsTrigger>
            <TabsTrigger value="viewers">{c.tabViewers}</TabsTrigger>
          </TabsList>
          <TabsContent value="overview" className="text-sm text-muted-foreground">
            {c.tabContent}
          </TabsContent>
          <TabsContent value="history" className="text-sm text-muted-foreground">
            {c.tabHistory}
          </TabsContent>
          <TabsContent value="viewers" className="text-sm text-muted-foreground">
            {c.tabViewers}
          </TabsContent>
        </Tabs>
        <div className="grid grid-cols-1 items-start gap-5 sm:grid-cols-[220px_minmax(0,1fr)]">
          <nav aria-label={c.navigation} className="flex flex-col gap-0.5">
            <a
              href="#ds-1"
              onClick={(e) => e.preventDefault()}
              aria-current="page"
              className={navItemClass}
            >
              <NavIcons.NavOverviewIcon />
              {t('nav.overview')}
            </a>
            <a href="#ds-2" onClick={(e) => e.preventDefault()} className={navItemClass}>
              <NavIcons.NavAccountsIcon />
              {t('nav.accounts')}
              <Count className="ml-auto">2</Count>
            </a>
            <a href="#ds-3" onClick={(e) => e.preventDefault()} className={navItemClass}>
              <NavIcons.NavAboutIcon />
              {t('nav.about')}
              <span className="ml-auto inline-block size-2 rounded-full bg-primary" />
            </a>
          </nav>
          <TabBarDemo />
        </div>
      </Panel>

      <Panel title={c.labels}>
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
          <Badge variant="solid">{c.roleSuper}</Badge>
          <Badge variant="brand">{c.roleAdmin}</Badge>
          <Badge>{c.roleUser}</Badge>
          <Badge className="mono">{c.scope}</Badge>
          <Count>3</Count>
          <Count variant="soft">12</Count>
        </div>
        <div className="flex max-w-[420px] flex-col gap-2">
          <Progress value={40} tone="sync" label={c.syncNow} />
          <Progress value={100} label={c.verify} />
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

      <Panel title={c.table}>
        <TableScroll
          label={c.tableLabel}
          className="hidden rounded-[10px] border border-border sm:block"
        >
          <Table>
            <thead>
              <tr>
                <Th>{c.started}</Th>
                <Th>{c.result}</Th>
                <Th numeric>{c.added}</Th>
                <Th numeric>{c.failed}</Th>
              </tr>
            </thead>
            <tbody>
              <Tr>
                <Td className="tabular-nums">{c.today}</Td>
                <Td>
                  <Pill tone="ok">{c.success}</Pill>
                </Td>
                <Td numeric>24</Td>
                <Td numeric>0</Td>
              </Tr>
              <Tr selected>
                <Td className="tabular-nums">{c.nov21}</Td>
                <Td>
                  <Pill tone="warn">{c.partial}</Pill>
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
            title={c.today}
            aside={<Pill tone="ok">{c.success}</Pill>}
            fields={[
              { label: c.added, value: '24' },
              { label: c.failed, value: '0' },
            ]}
          />
          <CardListItem
            title={c.nov21}
            aside={<Pill tone="warn">{c.partial}</Pill>}
            fields={[
              { label: c.added, value: '41' },
              { label: c.failed, value: <span className="font-semibold text-st-err">2</span> },
            ]}
          />
        </CardList>
        <p className="text-cap text-muted-foreground">{c.tableNote}</p>
      </Panel>

      <Panel title={c.alerts}>
        <Alert tone="info" icon={<Icons.SyncIcon />}>
          <p>{c.alertInfo}</p>
        </Alert>
        <Alert tone="warn">
          <p>{c.alertWarn}</p>
        </Alert>
        <Alert tone="err">
          <p>{c.alertErr}</p>
        </Alert>
        <Alert tone="ok">
          <p>{c.alertOk}</p>
        </Alert>
        <div className="flex w-fit items-center gap-3 rounded-xl bg-foreground py-3 pr-3.5 pl-4 text-[14px] leading-5 text-background shadow-e3">
          <Icons.CheckIcon />
          <span>{c.toast}</span>
          <Button
            variant="ghost"
            size="sm"
            className="text-background hover:not-disabled:bg-background/12"
          >
            {c.toastAction}
          </Button>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button
            size="sm"
            onClick={() =>
              toast({
                title: c.toast,
                action: { label: c.toastAction, altText: c.toastAction, onClick: () => undefined },
              })
            }
          >
            {c.showToast}
          </Button>
          <Tooltip content={c.tooltip}>
            <Button size="sm" variant="ghost">
              {c.tooltipTrigger}
            </Button>
          </Tooltip>
        </div>
      </Panel>

      <Panel title={c.dialogs} className="bg-muted">
        <div
          role="group"
          aria-label={c.dialogTitle}
          className="flex max-w-[460px] flex-col rounded-2xl border border-border bg-popover shadow-e3"
        >
          <div className="flex flex-col gap-1.5 px-[22px] pt-5 pb-2">
            <p className="text-lg">{c.dialogTitle}</p>
            <p className="text-sm text-muted-foreground">{c.dialogBody}</p>
          </div>
          <div className="flex justify-end gap-2 px-[22px] pt-3.5 pb-[18px]">
            <Button variant="ghost">{t('common.cancel')}</Button>
            <Button variant="danger">{c.removeAccount}</Button>
          </div>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button size="sm" onClick={() => setConfirm(true)}>
            {c.openDialog}
          </Button>
          <Sheet>
            <SheetTrigger asChild>
              <Button size="sm">{c.openSheet}</Button>
            </SheetTrigger>
            <SheetContent>
              <div className="flex flex-col gap-2 px-5 pt-4 pb-4">
                <SheetTitle className="text-lg">{c.sheetTitle}</SheetTitle>
                <SheetDescription className="text-sm text-muted-foreground">
                  {c.sheetBody}
                </SheetDescription>
              </div>
            </SheetContent>
          </Sheet>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button size="sm">
                <Icons.DownloadIcon size={16} />
                {c.openMenu}
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent>
              <DropdownMenuItem>{c.menuWeb}</DropdownMenuItem>
              <DropdownMenuItem>{c.menuOriginal}</DropdownMenuItem>
              <DropdownMenuItem>{c.menuLive}</DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
        <ConfirmDialog
          open={confirm}
          onOpenChange={setConfirm}
          title={c.dialogTitle}
          description={c.dialogBody}
          confirmLabel={c.removeAccount}
          onConfirm={() => {
            setConfirm(false)
            toast({ title: c.removed })
          }}
        />
      </Panel>

      <Panel title={c.states}>
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          <EmptyState icon={<Icons.AlbumIcon />} title={c.emptyTitle}>
            {c.emptyBody}
          </EmptyState>
          <ErrorState
            title={c.errorTitle}
            details={c.errorDetails}
            action={<Button size="sm">{t('common.retry')}</Button>}
          >
            {c.errorBody}
          </ErrorState>
        </div>
        <div className="flex flex-col gap-2" aria-hidden="true">
          <Skeleton className="h-5 w-1/3" />
          <Skeleton className="h-4 w-2/3" />
          <Skeleton className="h-24" />
        </div>
      </Panel>

      <Panel title={c.version} className="lg:col-span-2">
        <Card className="overflow-hidden">
          <VersionCompare
            current="1.3.2"
            currentNote={c.builtOn}
            next="1.4.0"
            nextNote={c.releaseNote}
            channel={c.stable}
          />
        </Card>
        <div className="max-w-[390px]">
          <VersionCompare compact current="1.3.2" next="1.4.0" nextNote={c.releasePhone} />
        </div>
      </Panel>

      <Panel title={c.stepper} className="lg:col-span-2">
        <StepBar
          label={c.stepsLabel}
          current={1}
          minWidth={150}
          steps={c.freeSteps.map((label) => ({ label }))}
        />
        <StepList
          label={c.stepsLabel}
          current={3}
          steps={c.steps.map((label, index) => ({ label, detail: c.stepDetails[index] }))}
          className="max-w-[640px]"
        />
        <StepList
          label={c.stepsLabel}
          current={0}
          steps={c.steps.map((label, index) => ({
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

export function Component() {
  const { d, i18n: instance } = useDs()
  usePageTitle(d('title'))
  const theme = useThemePreference()
  const setTheme = useSetTheme()
  const setLanguage = useSetLanguage()
  const sections = [
    'tokens',
    'status',
    'type',
    'space',
    'icons',
    'navIcons',
    'mark',
    'components',
  ] as const
  return (
    <main
      id="main"
      className="mx-auto flex w-full max-w-[1440px] flex-col gap-14 px-4 py-10 md:px-[72px] md:py-16"
    >
      <header className="flex flex-wrap items-end gap-8">
        <div className="flex-[1_1_600px]">
          <h1 className="text-display">{d('title')}</h1>
          <p className="max-w-[720px] text-body text-muted-foreground">{d('lead')}</p>
        </div>
        <div className="flex flex-wrap items-center gap-3">
          <SegmentedControl<ThemePreference>
            aria-label={d('theme')}
            value={theme}
            onValueChange={setTheme}
            options={[
              { value: 'system', label: instance.t('me.preferences.system') },
              { value: 'light', label: instance.t('me.preferences.light') },
              { value: 'dark', label: instance.t('me.preferences.dark') },
            ]}
          />
          <SegmentedControl
            aria-label={d('language')}
            value={instance.language === 'en' ? 'en' : 'zh-TW'}
            onValueChange={(value) => setLanguage(value)}
            options={languages.map((language) => ({
              value: language,
              label: <span lang={language}>{resources[language].translation.meta.nativeName}</span>,
            }))}
          />
        </div>
      </header>
      <nav aria-label={d('toc')} className="flex flex-wrap gap-2">
        {sections.map((id) => (
          <Chip key={id} onClick={() => document.getElementById(id)?.scrollIntoView()}>
            {d(`sections.${id}`)}
          </Chip>
        ))}
      </nav>
      <Section id="tokens" title={d('sections.tokens')}>
        <Colours />
        <ContrastTable />
      </Section>
      <Section id="status" title={d('sections.status')}>
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
          <StatusRow dark={false} />
          <StatusRow dark />
        </div>
      </Section>
      <div className="grid grid-cols-1 gap-12 xl:grid-cols-2">
        <Section id="type" title={d('sections.type')}>
          <TypeScale />
        </Section>
        <Section id="space" title={d('sections.space')}>
          <SpaceRadiiShadows />
        </Section>
      </div>
      <Section id="icons" title={d('sections.icons')}>
        <IconGrid />
      </Section>
      <Section id="navIcons" title={d('sections.navIcons')} lead={d('navIconsLead')}>
        <div className="grid grid-cols-1 gap-6 lg:grid-cols-2">
          <NavDemo dark={false} current="nav.photos" />
          <NavDemo dark current="nav.about" />
        </div>
        <NavIconTable />
      </Section>
      <Section id="mark" title={d('sections.mark')}>
        <div className="flex flex-wrap items-center gap-4">
          <Card className="flex items-center gap-3.5 px-[22px] py-[18px]">
            <ProductMark size={48} label={instance.t('app.name')} />
            <span className="text-lg">{instance.t('app.name')}</span>
          </Card>
          <Card className="dark flex items-center gap-3.5 bg-card px-[22px] py-[18px] text-foreground">
            <ProductMark size={48} />
            <span className="text-lg">{instance.t('app.name')}</span>
          </Card>
          <Card className="flex items-center gap-3.5 px-[22px] py-[18px]">
            <ProductMark size={88} busy label={d('busy')} />
            <span className="max-w-[240px] text-cap text-muted-foreground">{d('busy')}</span>
          </Card>
        </div>
      </Section>
      <Section id="components" title={d('sections.components')}>
        <Components />
      </Section>
    </main>
  )
}
