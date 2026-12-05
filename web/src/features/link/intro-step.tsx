import { Trans, useTranslation } from 'react-i18next'

import { FlowFrame } from './flow-frame'
import type { FrameProps } from './step-types'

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
  const strong = { strong: <strong className="font-semibold" /> }
  // Only the owner and the viewers see the photos: administrators, the super
  // administrator too, manage the account without seeing them.
  const who = forSomeoneElse ? (
    <Trans
      i18nKey="The owner, and the viewers you add in the owner step; nobody else. <strong>Administrators and the super administrator manage the account's settings and syncing but don't see its photos</strong>, so you don't see an account you link for someone else either. The super administrator can sign in as the owner, and each time is written to the audit log."
      components={strong}
    />
  ) : (
    <Trans
      i18nKey="You, as the owner, and the viewers you or an administrator add later; nobody else. <strong>Administrators and the super administrator manage the account's settings and syncing but don't see its photos.</strong> The super administrator can sign in as you, and each time is written to the audit log."
      components={strong}
    />
  )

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
