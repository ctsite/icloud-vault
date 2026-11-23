import type { Page } from '@playwright/test'

/**
 * Calls the API from the page, as the website would (with the session's
 * CSRF token), to check that the mock refuses what the page does not offer.
 */
export async function callApi(
  page: Page,
  method: 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE',
  path: string,
  body?: unknown,
): Promise<{ status: number; body: { code?: string; message?: string } | null }> {
  return page.evaluate(
    async ({ method, path, body }) => {
      const session = (await (await fetch('/api/v1/session')).json()) as { csrfToken: string }
      const headers: Record<string, string> = { 'X-CSRF-Token': session.csrfToken }
      if (body !== undefined) headers['Content-Type'] = 'application/json'
      const response = await fetch(`/api/v1${path}`, {
        method,
        headers,
        body: body === undefined ? undefined : JSON.stringify(body),
      })
      const text = await response.text()
      return {
        status: response.status,
        body: text ? (JSON.parse(text) as { code?: string; message?: string }) : null,
      }
    },
    { method, path, body },
  )
}

/** A regular expression matching text that starts with these words. */
export function startsWith(text: string): RegExp {
  return new RegExp(`^${text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}`)
}

/** Ten thirty in the morning in Taipei: seeded times ("today 03:12") are in the past. */
export const morning = new Date('2026-11-24T10:30:00+08:00')
