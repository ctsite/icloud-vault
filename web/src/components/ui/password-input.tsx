import { useState } from 'react'
import { useTranslation } from 'react-i18next'

import { Button } from './button'
import { Input, type InputProps } from './input'

import { EyeIcon, EyeOffIcon } from '@/components/icons/icons'
import { cn } from '@/lib/utils'

/** A password field with a 44 × 44 show/hide button inside its right edge. */
export function PasswordInput({ className, ...props }: Omit<InputProps, 'type'>) {
  const { t } = useTranslation()
  const [visible, setVisible] = useState(false)
  return (
    <div className="relative flex items-center">
      <Input
        {...props}
        type={visible ? 'text' : 'password'}
        autoCapitalize="none"
        autoCorrect="off"
        spellCheck={false}
        className={cn('pr-[52px] md:pr-[52px]', className)}
      />
      <Button
        variant="ghost"
        size="touch"
        className="absolute right-0.5"
        aria-label={visible ? t('common.hidePassword') : t('common.showPassword')}
        aria-pressed={visible}
        onClick={() => setVisible((v) => !v)}
      >
        {visible ? <EyeOffIcon /> : <EyeIcon />}
      </Button>
    </div>
  )
}
