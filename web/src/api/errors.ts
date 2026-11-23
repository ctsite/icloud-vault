import type { Problem } from './types'

import type { DynamicT } from '@/i18n/dynamic'

/**
 * Error codes the website knows how to word. The server sends one in every
 * error body (`code`); docs/api.md lists when each is used.
 */
export const errorCodes = [
  'auth.unauthenticated',
  'auth.invalid_credentials',
  'auth.locked',
  'auth.totp_required',
  'auth.totp_invalid',
  'auth.recovery_code_invalid',
  'auth.password_incorrect',
  'auth.forbidden',
  'csrf.invalid',
  'setup.code_invalid',
  'setup.code_required',
  'setup.already_complete',
  'validation.failed',
  'username.taken',
  'username.invalid',
  'display_name.required',
  'password.too_short',
  'password.too_long',
  'password.same_as_current',
  'totp.not_enabled',
  'totp.already_enabled',
  'totp.setup_expired',
  'not_found',
  'rate_limited',
  'server.error',
  'server.unavailable',
  'network.unreachable',
] as const

export type ErrorCode = (typeof errorCodes)[number]

export function isKnownCode(code: string): code is ErrorCode {
  return (errorCodes as readonly string[]).includes(code)
}

export class ApiError extends Error {
  readonly status: number
  readonly code: string
  readonly params: Record<string, string | number>
  readonly fields: Record<string, string>
  readonly detail: string | undefined

  constructor(problem: Partial<Problem> & { status: number; code: string }) {
    super(problem.detail ?? problem.title ?? problem.code)
    this.name = 'ApiError'
    this.status = problem.status
    this.code = problem.code
    this.params = problem.params ?? {}
    this.fields = problem.fields ?? {}
    this.detail = problem.detail
  }

  /** The error code of one field, for validation errors. */
  field(name: string): string | undefined {
    return this.fields[name]
  }
}

export function isApiError(error: unknown): error is ApiError {
  return error instanceof ApiError
}

/**
 * The translated message for an error: what happened and what to do next.
 * Unknown codes fall back to a generic message by status.
 */
export function errorMessage(t: DynamicT, error: unknown): string {
  if (!isApiError(error)) return t('errors.unknown')
  const params = { ...error.params }
  if (typeof params.retryAfterSeconds === 'number') {
    params.minutes = Math.max(1, Math.ceil(params.retryAfterSeconds / 60))
  }
  if (isKnownCode(error.code)) {
    if (error.code === 'auth.invalid_credentials' && typeof params.remainingAttempts !== 'number') {
      return t('errors.auth.invalid_credentials_plain')
    }
    return t(`errors.${error.code}`, { ...params, count: Number(params.remainingAttempts ?? 0) })
  }
  if (error.status >= 500) return t('errors.server.error')
  return t('errors.unknown')
}

/** The translated message for a field's error code, or undefined. */
export function fieldMessage(
  t: DynamicT,
  error: unknown,
  field: string,
  params: Record<string, string | number> = {},
): string | undefined {
  if (!isApiError(error)) return undefined
  const code = error.field(field)
  if (!code) return undefined
  return isKnownCode(code)
    ? t(`errors.${code}`, { ...error.params, ...params })
    : t('errors.unknown')
}
