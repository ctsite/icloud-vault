import type { TFunction } from 'i18next'

import type { FieldProblem, MessageArgs, Problem } from './types'

import { formatArgs } from '@/lib/format'

export class ApiError extends Error {
  readonly status: number
  /** Machine-readable, for program logic. */
  readonly code: string
  /** English text with {placeholders}, the key the website translates. */
  readonly serverMessage: string | undefined
  readonly args: MessageArgs
  readonly fields: Record<string, FieldProblem>
  readonly detail: string | undefined

  constructor(problem: Partial<Problem> & { status: number; code: string }) {
    super(problem.detail ?? problem.message ?? problem.code)
    this.name = 'ApiError'
    this.status = problem.status
    this.code = problem.code
    this.serverMessage = problem.message
    this.args = problem.args ?? {}
    this.fields = problem.fields ?? {}
    this.detail = problem.detail ?? undefined
  }

  /** What is wrong with one field, for validation errors. */
  field(name: string): FieldProblem | undefined {
    return this.fields[name]
  }
}

export function isApiError(error: unknown): error is ApiError {
  return error instanceof ApiError
}

/**
 * Translates a message from the server; without a translation the English
 * shows as it is. The arguments go in `replace`, so one named `count`,
 * `context`, `lng` or `defaultValue` only fills its placeholder and never
 * changes the lookup, and `nest: false` keeps the text from pulling in other
 * entries.
 */
export function serverText(t: TFunction, message: string, args: MessageArgs = {}): string {
  return t(message, { replace: formatArgs(args), nest: false })
}

/**
 * What went wrong and what to do next, in the reader's language: the
 * server's message when it sent one, else wording by what happened.
 */
export function errorMessage(t: TFunction, error: unknown): string {
  if (!isApiError(error)) {
    return t(
      'Something unexpected went wrong. Try again; if it keeps happening, give the details to an administrator.',
    )
  }
  if (error.serverMessage) return serverText(t, error.serverMessage, error.args)
  if (error.code === 'network.unreachable') {
    return t("Can't reach Vault for iCloud. Check the network connection and try again.")
  }
  if (error.status === 401) return t('Your sign-in has expired. Please sign in again.')
  if (error.status === 503) {
    return t('The service is unavailable for the moment, perhaps restarting. Try again shortly.')
  }
  if (error.status >= 500) {
    return t(
      'The server ran into an error. Try again later; if it keeps happening, check the service log.',
    )
  }
  return t(
    'Something unexpected went wrong. Try again; if it keeps happening, give the details to an administrator.',
  )
}

/** The translated message for one field, or undefined. */
export function fieldMessage(t: TFunction, error: unknown, field: string): string | undefined {
  if (!isApiError(error)) return undefined
  const problem = error.field(field)
  return problem ? serverText(t, problem.message, problem.args) : undefined
}

/** Whether a request failed for one of these codes. */
export function hasCode(error: unknown, ...codes: string[]): boolean {
  return isApiError(error) && codes.includes(error.code)
}
