import { useTranslation } from 'react-i18next'

import { Progress } from '@/components/ui/progress'
import { passwordStrength, strengthLevel } from '@/lib/password'
import { cn } from '@/lib/utils'

/** Four bars and a word; colour follows the strength, the word says it too. */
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
      <span className={cn('text-cap font-semibold', password ? textTone : 'text-muted-foreground')}>
        {t('password.strength', { level: t(`password.level.${strengthLevel[strength]}`) })}
      </span>
    </div>
  )
}
