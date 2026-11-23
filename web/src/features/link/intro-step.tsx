import { Trans, useTranslation } from 'react-i18next'

import { FlowFrame } from './flow-frame'
import type { FrameProps } from './step-types'

import { useCurrentUser, useSuperAdministrator } from '@/api/queries'
import { CheckIcon, CloseIcon, EyeIcon, PhoneIcon } from '@/components/icons/icons'
import { Alert } from '@/components/ui/alert'
import { Button } from '@/components/ui/button'

function Item({ ok, children }: { ok: boolean; children: string }) {
  return (
    <li className={ok ? 'flex gap-2.5 text-sm' : 'flex gap-2.5 text-sm text-muted-foreground'}>
      {ok ? (
        <CheckIcon size={18} className="mt-0.5 text-st-ok" />
      ) : (
        <CloseIcon size={18} className="mt-0.5" />
      )}
      <span>{children}</span>
    </li>
  )
}

/** Step 1: what linking needs, what is not supported, and who will see the photos. */
export function IntroStep({
  frame,
  forSomeoneElse,
  next,
}: {
  frame: FrameProps
  /** An administrator adding an account and choosing its owner. */
  forSomeoneElse: boolean
  next: () => void
}) {
  const { t } = useTranslation()
  const user = useCurrentUser()
  const superAdmin = useSuperAdministrator()
  const iAmSuperAdmin = superAdmin?.id === user.id
  const strong = { strong: <strong className="font-semibold" /> }

  let who
  if (forSomeoneElse) {
    who = iAmSuperAdmin ? (
      t(
        "You choose the owner after signing in. As the super administrator, you see every account's photos; others see them once the owner or an administrator adds them as viewers.",
      )
    ) : (
      <Trans
        i18nKey="You choose the owner after signing in. <strong>The super administrator, {name}, can also see this account's photos</strong>; others see them once the owner or an administrator adds them as viewers."
        values={{ name: superAdmin?.displayName ?? '' }}
        components={strong}
      />
    )
  } else {
    who = iAmSuperAdmin ? (
      t(
        "You are the owner. As the super administrator, you see every account's photos anyway. Others see them once you or an administrator add them as viewers.",
      )
    ) : (
      <Trans
        i18nKey="You are the owner. <strong>The super administrator, {name}, can also see this account's photos</strong> without you granting access. Others see them once you or an administrator add them as viewers."
        values={{ name: superAdmin?.displayName ?? '' }}
        components={strong}
      />
    )
  }

  return (
    <FlowFrame
      {...frame}
      primary={
        <Button variant="primary" size="lg" block className="md:w-auto" onClick={next}>
          {t('Next', { context: 'step' })}
        </Button>
      }
    >
      <div className="flex flex-col gap-2">
        <h1 className="text-xl">{t('Before you start')}</h1>
        <p className="text-body text-muted-foreground">
          {t(
            'Vault for iCloud backs up the photos and videos of this Apple ID to the NAS, with albums, favourites and more. Syncing only reads iCloud; once a photo is backed up, it stays here even if it is deleted in iCloud.',
          )}
        </p>
      </div>
      <section aria-labelledby="link-need" className="flex flex-col gap-2.5">
        <h2 id="link-need" className="text-sm font-semibold">
          {t('You need')}
        </h2>
        <ul className="m-0 flex list-none flex-col gap-2.5 p-0">
          <Item ok>{t('The Apple ID and its password')}</Item>
          <Item ok>
            {t('An iPhone, iPad or Mac signed in to this Apple ID nearby, to receive the code')}
          </Item>
        </ul>
      </section>
      <section aria-labelledby="link-unsupported" className="flex flex-col gap-2.5">
        <h2 id="link-unsupported" className="text-sm font-semibold">
          {t('Not supported yet')}
        </h2>
        <ul className="m-0 flex list-none flex-col gap-2.5 p-0">
          <Item ok={false}>{t('Accounts with Advanced Data Protection turned on')}</Item>
          <Item ok={false}>{t('Accounts that sign in with a security key')}</Item>
          <Item ok={false}>{t('Accounts that get codes only by text message')}</Item>
        </ul>
      </section>
      {forSomeoneElse ? (
        <Alert tone="info" icon={<PhoneIcon />}>
          <div className="flex flex-col gap-1">
            <p className="font-semibold">{t('Adding an account for someone else?')}</p>
            <p className="text-sm">
              {t(
                'The code goes to their iPhone, iPad or Mac, so have them nearby, or do this together.',
              )}
            </p>
          </div>
        </Alert>
      ) : null}
      <Alert tone="neutral" icon={<EyeIcon />}>
        <div className="flex flex-col gap-1">
          <p className="font-semibold">{t("Who can see this account's photos")}</p>
          <p className="text-sm">{who}</p>
        </div>
      </Alert>
    </FlowFrame>
  )
}
