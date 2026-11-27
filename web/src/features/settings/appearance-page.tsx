import { useId, type ReactNode } from 'react'
import { useTranslation } from 'react-i18next'

import { useCurrentUser } from '@/api/queries'
import type { ThemePreference } from '@/api/types'
import { useSetLanguage, useSetTheme } from '@/app/preferences'
import { PageBody, PageHeader } from '@/components/shell/page'
import { SegmentedControl } from '@/components/ui/segmented'
import { languages, nativeName } from '@/i18n'
import { adminDescription, navLabel } from '@/i18n/labels'
import { useThemePreference } from '@/lib/theme'
import {
  setTransparencyPreference,
  useTransparencyPreference,
  type TransparencyPreference,
} from '@/lib/transparency'
import { cn } from '@/lib/utils'

/** A choice drawn as a small picture of the site with its name under it. */
function PictureChoice({
  name,
  value,
  checked,
  onChange,
  title,
  description,
  picture,
}: {
  name: string
  value: string
  checked: boolean
  onChange: () => void
  title: string
  description: string
  picture: ReactNode
}) {
  const id = useId()
  return (
    <label
      className={cn(
        'flex min-w-0 cursor-pointer flex-col gap-3 rounded-2xl border border-border bg-card p-3',
        'has-checked:border-primary has-checked:shadow-[0_0_0_1px_var(--primary)]',
        'has-focus-visible:outline-2 has-focus-visible:outline-offset-2 has-focus-visible:outline-ring',
      )}
    >
      <span
        aria-hidden="true"
        className="block h-[104px] overflow-hidden rounded-[10px] border border-border"
      >
        {picture}
      </span>
      <span className="flex items-start gap-2.5 px-1 pb-1">
        <input
          type="radio"
          name={name}
          value={value}
          checked={checked}
          onChange={onChange}
          aria-labelledby={`${id}-title`}
          aria-describedby={`${id}-description`}
          className="mt-[3px] size-[18px] shrink-0 accent-primary focus-visible:outline-none"
        />
        <span className="flex min-w-0 flex-col">
          <span id={`${id}-title`} className="text-sm font-semibold">
            {title}
          </span>
          <span id={`${id}-description`} className="text-cap text-muted-foreground">
            {description}
          </span>
        </span>
      </span>
    </label>
  )
}

/** A tiny page: a bar, a line of text and three photos, light or dark. */
function SitePicture({ dark }: { dark: boolean }) {
  return (
    <span className={cn('relative block size-full', dark ? 'bg-[#131617]' : 'bg-[#f7f8f8]')}>
      <span
        className={cn(
          'absolute top-2.5 left-2.5 h-3.5 w-14 rounded-full shadow-sm',
          dark ? 'bg-[#2c3235]' : 'bg-white',
        )}
      />
      <span
        className={cn(
          'absolute top-9 left-2.5 h-1.5 w-9 rounded-sm opacity-80',
          dark ? 'bg-[#e8eced]' : 'bg-[#161a1b]',
        )}
      />
      <span className="absolute inset-x-2.5 top-[52px] bottom-0 grid grid-cols-3 gap-[3px]">
        <span className="rounded-t-[2px] bg-gradient-to-b from-[#e9b97a] to-[#4b5a7a]" />
        <span className="rounded-t-[2px] bg-gradient-to-b from-[#bfe0d4] to-[#2f6e5e]" />
        <span className="rounded-t-[2px] bg-gradient-to-b from-[#f2d3a0] to-[#c97a4a]" />
      </span>
    </span>
  )
}

/** A photo with a bar of the navigation over it, of glass or solid. */
function GlassPicture({ solid }: { solid: boolean }) {
  return (
    <span className="relative block size-full bg-gradient-to-b from-[#f0b979] via-[#c9775a] to-[#3b4462]">
      <span className="absolute top-[56px] left-1/2 size-8 -translate-x-1/2 rounded-full bg-[#fde3a7]" />
      <span
        className={cn(
          'absolute top-3 left-3 flex h-8 items-center gap-3 rounded-full px-3.5 text-[12px] font-semibold text-[#161a1b]',
          solid
            ? 'bg-white'
            : 'border border-white/50 bg-[rgba(247,248,248,0.64)] backdrop-blur-[10px]',
        )}
      >
        <span className="h-1.5 w-6 rounded-sm bg-current opacity-70" />
        <span className="h-1.5 w-6 rounded-sm bg-current opacity-70" />
        <span className="h-1.5 w-6 rounded-sm bg-current opacity-70" />
      </span>
    </span>
  )
}

/**
 * Settings › Appearance and language. Each choice applies at once (no
 * Apply button). The appearance is kept on the server too, so it follows
 * the person; transparency belongs to this browser (lib/transparency.ts).
 * The viewer is always black, whatever is chosen.
 */
export function Component() {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const theme = useThemePreference()
  const setTheme = useSetTheme()
  const transparency = useTransparencyPreference()
  const setLanguage = useSetLanguage()
  const themeName = useId()
  const glassName = useId()
  const languageLabel = useId()
  const themes: {
    value: ThemePreference
    title: string
    description: string
    picture: ReactNode
  }[] = [
    {
      value: 'system',
      title: t('System'),
      description: t('Light or dark as the device is set'),
      picture: (
        <span className="grid size-full grid-cols-2">
          <SitePicture dark={false} />
          <SitePicture dark />
        </span>
      ),
    },
    {
      value: 'light',
      title: t('Light'),
      description: t('Always light'),
      picture: <SitePicture dark={false} />,
    },
    {
      value: 'dark',
      title: t('Dark'),
      description: t('Always dark'),
      picture: <SitePicture dark />,
    },
  ]
  const glass: {
    value: TransparencyPreference
    title: string
    description: string
    picture: ReactNode
  }[] = [
    {
      value: 'system',
      title: t('System'),
      description: t(
        'Bars and menus are translucent, unless the device asks for less transparency or more contrast',
      ),
      picture: <GlassPicture solid={false} />,
    },
    {
      value: 'reduce',
      title: t('Reduce transparency'),
      description: t('Bars, menus and panels are solid; the layout stays the same'),
      picture: <GlassPicture solid />,
    },
  ]
  return (
    <PageBody width="narrow">
      <PageHeader
        title={navLabel(t, 'appearance')}
        description={adminDescription(t, 'appearance')}
      />
      <section aria-labelledby={`${themeName}-h`} className="flex flex-col gap-2.5">
        <h2 id={`${themeName}-h`} className="px-1 text-md">
          {t('Appearance')}
          <span className="ml-2 text-cap font-normal text-muted-foreground">
            {t('Photos are always shown on black')}
          </span>
        </h2>
        <div
          role="radiogroup"
          aria-labelledby={`${themeName}-h`}
          className="grid gap-3 sm:grid-cols-3"
        >
          {themes.map((choice) => (
            <PictureChoice
              key={choice.value}
              name={themeName}
              value={choice.value}
              checked={theme === choice.value}
              onChange={() => setTheme(choice.value)}
              title={choice.title}
              description={choice.description}
              picture={choice.picture}
            />
          ))}
        </div>
      </section>
      <section aria-labelledby={`${glassName}-h`} className="flex flex-col gap-2.5">
        <h2 id={`${glassName}-h`} className="px-1 text-md">
          {t('Transparency')}
          <span className="ml-2 text-cap font-normal text-muted-foreground">
            {t('The top bar, the tab bar, menus and panels')}
          </span>
        </h2>
        <div
          role="radiogroup"
          aria-labelledby={`${glassName}-h`}
          className="grid gap-3 sm:grid-cols-2"
        >
          {glass.map((choice) => (
            <PictureChoice
              key={choice.value}
              name={glassName}
              value={choice.value}
              checked={transparency === choice.value}
              onChange={() => setTransparencyPreference(choice.value)}
              title={choice.title}
              description={choice.description}
              picture={choice.picture}
            />
          ))}
        </div>
        <p className="px-1 text-cap text-muted-foreground">
          {t(
            'Kept in this browser only. When the device has "Reduce transparency" or "Increase contrast" turned on, or the browser cannot blur, the surfaces are solid by themselves.',
          )}
        </p>
      </section>
      <section aria-labelledby={languageLabel} className="flex flex-col gap-2.5">
        <h2 id={languageLabel} className="px-1 text-md">
          {t('Language')}
        </h2>
        <div className="flex flex-wrap items-center gap-3 rounded-2xl border border-border bg-card px-4 py-3">
          <span className="flex min-w-0 flex-1 flex-col">
            <span className="text-sm font-semibold">{t('The language of the website')}</span>
            <span className="text-cap text-muted-foreground">
              {t('Notifications sent by email and the other channels use it too')}
            </span>
          </span>
          <SegmentedControl<string>
            aria-labelledby={languageLabel}
            value={user.preferences.language ?? 'browser'}
            onValueChange={(value) => setLanguage(value === 'browser' ? null : value)}
            options={[
              { value: 'browser', label: t('Follow the browser') },
              ...languages.map((code) => ({ value: code, label: nativeName(code) })),
            ]}
          />
        </div>
      </section>
    </PageBody>
  )
}
