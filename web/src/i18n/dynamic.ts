import type { TFunction } from 'i18next'

/**
 * `t` for keys built at run time (error codes, statuses, notification kinds).
 * Static keys keep using the typed `t`; the i18n completeness test checks
 * that every code the website can receive has wording in both languages.
 */
export type DynamicT = (key: string, options?: Record<string, unknown>) => string

export function dynamicT(t: TFunction): DynamicT {
  return t as unknown as DynamicT
}
