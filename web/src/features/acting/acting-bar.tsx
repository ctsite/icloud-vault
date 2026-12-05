import { useEffect, type ReactNode } from 'react'
import { Trans, useTranslation } from 'react-i18next'

import { rememberOwnColor, useActing, type Acting } from './acting'
import { useGoBack } from './go-back'

import { useSession } from '@/api/queries'
import { ChevronRightIcon, UndoIcon } from '@/components/icons/icons'
import { Avatar } from '@/components/ui/avatar'
import { Button, type ButtonProps } from '@/components/ui/button'
import { cn } from '@/lib/utils'

/** "Return to your account", wherever something can't be done while signed in as someone. */
export function ReturnButton({
  className,
  variant = 'secondary',
  size,
  children,
}: {
  className?: string
  variant?: ButtonProps['variant']
  size?: ButtonProps['size']
  children?: ReactNode
}) {
  const { t } = useTranslation()
  const back = useGoBack()
  return (
    <Button
      variant={variant}
      size={size}
      className={className}
      disabled={back.pending}
      onClick={back.go}
    >
      <UndoIcon />
      {children ?? t('Return to your account')}
    </Button>
  )
}

/** Both people: the super administrator, then the person. */
interface Face {
  displayName: string
  avatarColor: Acting['admin']['avatarColor']
}

export function ActingPair({
  acting,
  size = 'sm',
}: {
  acting: { admin: Face; person: Face }
  size?: 'sm' | 'default'
}) {
  return (
    <span aria-hidden="true" className="inline-flex shrink-0 items-center gap-0.5">
      <Avatar
        size={size}
        name={acting.admin.displayName}
        colorIndex={acting.admin.avatarColor}
        className="shadow-[0_0_0_1.5px_var(--background)]"
      />
      <ChevronRightIcon size={size === 'sm' ? 14 : 16} className="opacity-70" />
      <Avatar
        size={size}
        name={acting.person.displayName}
        colorIndex={acting.person.avatarColor}
        className="shadow-[0_0_0_1.5px_var(--background)]"
      />
    </span>
  )
}

/**
 * The bar at the very top while the super administrator is signed in as
 * someone: who, and the way back. It stays above everything, dialogs too,
 * and the page's own bars sit below it (`--acting-bar`).
 */
export function ActingBar() {
  const { t } = useTranslation()
  const session = useSession().data
  const acting = useActing()
  const back = useGoBack()
  useEffect(() => rememberOwnColor(session), [session])
  const on = acting !== null
  useEffect(() => {
    const root = document.documentElement
    if (on) root.dataset.acting = ''
    else delete root.dataset.acting
    return () => {
      delete root.dataset.acting
    }
  }, [on])
  if (!acting) return null
  return (
    <aside
      aria-label={t('Signed in as someone else')}
      className="sticky top-0 z-[60] flex h-(--acting-bar) items-center justify-center gap-3 bg-foreground px-5 text-[14px] leading-5 text-background max-md:justify-start max-md:gap-2 max-md:px-3"
    >
      <span className="max-md:hidden">
        <ActingPair acting={acting} />
      </span>
      <span className="md:hidden">
        <Avatar
          size="sm"
          name={acting.person.displayName}
          colorIndex={acting.person.avatarColor}
          className="shadow-[0_0_0_1.5px_var(--background)]"
        />
      </span>
      {/* The text runs are flex items, so only the name is cut short; `pre` keeps the spaces
          beside it, which a flex item would drop at its ends. */}
      <p className="flex min-w-0 whitespace-pre max-md:flex-1 max-md:flex-wrap max-md:content-center max-md:text-[13.5px] max-md:leading-[17px]">
        <Trans
          i18nKey="Using the site as <b>{name}</b>"
          values={{ name: acting.person.displayName }}
          components={{ b: <b className="min-w-0 truncate font-bold max-md:max-w-full" /> }}
        />
      </p>
      <Button
        size="sm"
        className={cn(
          'relative h-[30px] max-md:h-[30px] shrink-0 rounded-full border-0 bg-background px-3.5 text-[13.5px] font-semibold text-foreground hover:bg-background/90',
          // A 44-pixel target on phones around the 30-pixel pill.
          'after:absolute after:-inset-y-[7px] after:inset-x-0 after:content-[""]',
          'focus-visible:outline-background',
        )}
        disabled={back.pending}
        onClick={back.go}
      >
        {t('Return to your account')}
      </Button>
    </aside>
  )
}
