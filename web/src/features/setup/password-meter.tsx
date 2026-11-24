import { useTranslation } from 'react-i18next'

import { Progress } from '@/components/ui/progress'
import { strengthText } from '@/i18n/labels'
import { passwordStrength } from '@/lib/password'
import { cn } from '@/lib/utils'

/**
 * Four bars and a word; colour follows the strength, the word says it too.
 * Advice only: any password that is not empty is accepted.
 */
export function PasswordMeter({ password, id }: { password: string; id?: string }) {
  const { t } = useTranslation()
  const strength = passwordStrength(password)
  const tone = strength <= 1 ? 'err' : strength === 2 ? 'warn' : 'brand'
  const textTone = strength <= 1 ? 'text-st-err' : strength === 2 ? 'text-st-warn' : 'text-st-ok'
  return (
    <div id={id} className="mt-0.5 flex items-center gap-2.5" aria-live="polite">
      <div aria-hidden="true" className="grid flex-1 grid-cols-4 gap-1">
        {[1, 2, 3, 4].map((bar) => (
          <Progress key={bar} value={password && strength >= bar ? 100 : 0} tone={tone} />
        ))}
      </div>
      <span className={cn('text-cap font-semibold', textTone)}>
        {strength === 0 ? null : strengthText(t, strength)}
      </span>
    </div>
  )
}
