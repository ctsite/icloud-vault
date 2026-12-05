import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useLayoutEffect, useRef, useState, type SubmitEvent } from 'react'
import { useTranslation } from 'react-i18next'
import { Link } from 'react-router'

import { elevatedUntil, useElevate } from '@/api/albums'
import { errorMessage, fieldMessage, hasCode } from '@/api/errors'
import { libraryApi, libraryKeys } from '@/api/library'
import { useSession } from '@/api/queries'
import { ChevronLeftIcon, EyeOffIcon, LockIcon } from '@/components/icons/icons'
import { TopBar } from '@/components/shell/page'
import { usePageTitle } from '@/components/shell/page-title'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'
import { Field } from '@/components/ui/field'
import { PasswordInput } from '@/components/ui/password-input'
import { EmptyState } from '@/components/ui/states'
import { useGridSelection } from '@/features/library/grid/selection'
import { PhotoGrid } from '@/features/library/photo-grid'
import { listSource, sourceKey } from '@/features/library/list-source'
import { UsePasskeyInstead } from '@/features/passkeys/confirm'
import { formatTime } from '@/lib/format'
import { useIsDesktop } from '@/lib/hooks'

import { Breadcrumb } from './album-parts'
import { GridTop, ListLayout, SelectButton } from './list-chrome'
import { useActing } from '@/features/acting/acting'
import { ActingIcon } from '@/features/acting/acting-icon'

const hidden = listSource({ area: 'hidden' })

/** The current time, read again when `until` comes, so the page closes on time. */
function useNowUntil(until: number): number {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const left = Math.max(0, until - Date.now())
    const timer = window.setTimeout(() => setNow(Date.now()), left + 50)
    return () => window.clearTimeout(timer)
  }, [until])
  return now
}

/**
 * Hidden: the photos hidden in iCloud, behind the site's password confirmed
 * again (`POST /session/elevate`, no two-step code). They stay open for 15
 * minutes (the session's `elevatedUntil`); then the password step comes back.
 */
export function Component() {
  const client = useQueryClient()
  const session = useSession().data
  const until = elevatedUntil(session)
  const now = useNowUntil(until)
  // The server may close the area before the time we know of (another tab, a restart).
  const [refusedAt, setRefusedAt] = useState(0)
  const open = until > now && until > refusedAt
  // The photos take the password form's place on the same address: they start
  // at the top, as a new page would, not where the form was scrolled to (their
  // title and Select would sit under the top bar). Coming back to them from
  // the viewer keeps the grid's own place.
  const wasOpen = useRef(open)
  useLayoutEffect(() => {
    if (open && !wasOpen.current) window.scrollTo({ top: 0 })
    wasOpen.current = open
  }, [open])
  useEffect(() => {
    if (open) return
    // Nothing of the hidden area stays in memory once it is closed.
    client.removeQueries({
      predicate: (query) => JSON.stringify(query.queryKey).includes(sourceKey(hidden)),
    })
  }, [open, client])
  return open ? <HiddenPhotos until={until} onRefused={() => setRefusedAt(until)} /> : <Gate />
}

function Gate() {
  const { t } = useTranslation()
  const desktop = useIsDesktop()
  // While signed in as someone, it takes the super administrator's own password.
  const acting = useActing()
  const elevate = useElevate()
  const [password, setPassword] = useState('')
  usePageTitle(t('Hidden'))
  const passwordError = fieldMessage(t, elevate.error, 'password')
  const otherError = elevate.error && !passwordError ? errorMessage(t, elevate.error) : null

  function submit(event: SubmitEvent<HTMLFormElement>) {
    event.preventDefault()
    if (!password) return
    elevate.mutate(password, { onSettled: () => setPassword('') })
  }

  return (
    // On phones the form fills the space the page has between the top bar and
    // the tab bar (the main area's own height), so its button sits at the
    // bottom, above the tab bar.
    <div className="flex flex-1 flex-col">
      {desktop ? (
        <TopBar />
      ) : (
        <div className="flex items-center px-1 pt-1.5">
          <Button variant="ghost" asChild className="h-11 gap-0.5 pr-3 pl-1.5">
            <Link to="/albums">
              <ChevronLeftIcon size={24} />
              {t('Albums')}
            </Link>
          </Button>
        </div>
      )}
      <form
        noValidate
        onSubmit={submit}
        className="flex flex-1 flex-col px-5 pt-8 pb-5 md:mx-auto md:w-full md:max-w-[440px] md:flex-none md:px-0 md:pt-16"
      >
        <div className="flex flex-col items-center gap-3.5 px-2 pt-6 pb-8 text-center">
          <span className="grid size-[72px] place-items-center rounded-full bg-muted text-foreground">
            <EyeOffIcon size={28} />
          </span>
          <h1 className="text-xl">{t('Hidden')}</h1>
          {acting ? (
            <>
              <p className="max-w-[400px] text-body text-muted-foreground">
                {t(
                  "These are the photos {name} hid in iCloud. You're using the site as them; to see the photos, enter your own ({admin}) password for this site.",
                  { name: acting.person.displayName, admin: acting.admin.displayName },
                )}
              </p>
              <p className="flex items-center gap-2 rounded-full bg-foreground px-3 py-1.5 text-cap text-background">
                <ActingIcon size={16} className="shrink-0" />
                {t("It's {admin}'s password, not {name}'s", {
                  admin: acting.admin.displayName,
                  name: acting.person.displayName,
                })}
              </p>
            </>
          ) : (
            <p className="max-w-[300px] text-body text-muted-foreground">
              {t(
                'These are the photos you hid in iCloud. Enter your sign-in password again to see them.',
              )}
            </p>
          )}
        </div>
        <Field
          label={
            acting
              ? t("{name}'s Vault for iCloud password", { name: acting.admin.displayName })
              : t('Vault for iCloud password')
          }
          error={passwordError}
          hint={
            acting
              ? t("Your own password: not {name}'s, and not an Apple ID's.", {
                  name: acting.person.displayName,
                })
              : t(
                  "The password you sign in to this site with, not your Apple ID's. For 15 minutes after, you won't be asked again.",
                )
          }
        >
          <PasswordInput
            size="lg"
            autoComplete="current-password"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
          />
        </Field>
        {otherError ? (
          <Alert
            tone={hasCode(elevate.error, 'auth.locked') ? 'warn' : 'err'}
            role="alert"
            className="mt-4"
          >
            <p>{otherError}</p>
          </Alert>
        ) : null}
        <div className="mt-auto pt-6 md:mt-6">
          <Button
            type="submit"
            variant="primary"
            size="lg"
            block
            disabled={!password || elevate.isPending}
          >
            {t('Show hidden photos')}
          </Button>
          <UsePasskeyInstead
            size="lg"
            block
            className="mt-3"
            disabled={elevate.isPending}
            label={
              acting ? t("Use {name}'s passkey", { name: acting.admin.displayName }) : undefined
            }
            onProof={(proof) => elevate.mutate(proof)}
          />
          {acting ? (
            <p className="mt-5 flex items-start gap-2 text-cap text-muted-foreground">
              <LockIcon size={16} className="mt-0.5 shrink-0" />
              {t(
                "For 15 minutes after, you aren't asked again; returning to your account closes it.",
              )}
            </p>
          ) : null}
        </div>
      </form>
    </div>
  )
}

function HiddenPhotos({ until, onRefused }: { until: number; onRefused: () => void }) {
  const { t, i18n } = useTranslation()
  const desktop = useIsDesktop()
  const heading = useRef<HTMLHeadingElement>(null)
  const selection = useGridSelection()
  // The list's size; a refusal here means the area closed on the server.
  const size = useQuery({
    queryKey: libraryKeys.buckets(hidden, 'none'),
    queryFn: ({ signal }) => libraryApi.buckets(hidden, 'none', { signal }),
    retry: false,
  })
  useEffect(() => {
    if (hasCode(size.error, 'auth.reauth_required')) onRefused()
  }, [size.error, onRefused])
  useEffect(() => {
    // Opening comes from the password form on the same address: take focus to the page.
    heading.current?.focus()
  }, [])
  const title = t('Hidden')
  usePageTitle(title)
  const description = t('Open until {time}. After that, enter your password again to see them.', {
    time: formatTime(until, i18n.language),
  })
  const total = size.data?.total
  return (
    <ListLayout selection={selection}>
      <PhotoGrid
        source={hidden}
        label={title}
        selection={selection}
        top={
          <GridTop>
            {desktop ? (
              <Breadcrumb trail={[{ to: '/albums', label: t('Albums') }]} current={title} />
            ) : (
              <div className="-mx-3 -mt-1.5 -mb-3 flex items-center">
                <Button variant="ghost" asChild className="h-11 gap-0.5 pr-3 pl-1.5">
                  <Link to="/albums">
                    <ChevronLeftIcon size={24} />
                    {t('Albums')}
                  </Link>
                </Button>
              </div>
            )}
            <div className="flex flex-wrap items-center gap-3">
              <div className="min-w-0 flex-[1_1_240px]">
                <h1 ref={heading} tabIndex={-1} className="text-xl outline-none">
                  {title}
                </h1>
                <p className="text-sm text-muted-foreground">{description}</p>
              </div>
              <SelectButton selection={selection} disabled={!total} />
            </div>
          </GridTop>
        }
        empty={
          <EmptyState
            icon={<EyeOffIcon />}
            title={t('No hidden photos')}
            as="h2"
            className="max-md:mx-4"
          >
            {t('Photos you hide in iCloud show up here, behind your password.')}
          </EmptyState>
        }
      />
    </ListLayout>
  )
}
