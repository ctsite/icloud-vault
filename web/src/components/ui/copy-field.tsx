import { useId } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from './button'
import { inputClass } from './input'
import { toast } from './toast'

import { CopyIcon } from '@/components/icons/icons'
import { copyText } from '@/lib/clipboard'
import { cn } from '@/lib/utils'

export interface CopyFieldProps {
  /** The field's accessible name (the label is visually hidden). */
  label: string
  value: string
  /** Machine strings (tokens, passwords made for someone) use the mono face. */
  mono?: boolean
  className?: string
}

/**
 * Something shown once to be copied (a new API token, a password made for
 * someone): a read-only field and a Copy button joined to it.
 */
export function CopyField({ label, value, mono = true, className }: CopyFieldProps) {
  const { t } = useTranslation()
  const id = useId()
  return (
    <div className={cn('flex min-w-0 items-stretch', className)}>
      <label className="sr-only" htmlFor={id}>
        {label}
      </label>
      <input
        id={id}
        readOnly
        value={value}
        onFocus={(event) => event.target.select()}
        className={cn(
          inputClass,
          'rounded-r-none md:rounded-r-none',
          mono && 'mono text-[15px] md:text-[14px]',
        )}
      />
      <Button
        className="h-auto rounded-l-none border-l-0 border-input bg-muted"
        onClick={() => {
          void copyText(value).then((copied) => {
            if (copied) toast({ title: t('Copied') })
          })
        }}
      >
        <CopyIcon size={16} />
        {t('Copy')}
      </Button>
    </div>
  )
}
