/**
 * Linking an iCloud account and signing in to Apple again: calls and queries
 * (docs/api/link.md).
 */
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { accountKeys, invalidateAccounts } from './accounts'
import { apiRequest, type RequestOptions } from './client'
import type {
  AccountDetail,
  AppleSession,
  LinkContext,
  NewAccountRequest,
  SignInAgainRequest,
  StartLinkRequest,
} from './types'

export const linkKeys = {
  context: ['link', 'context'] as const,
}

const session = (id: string) => `/apple/sessions/${encodeURIComponent(id)}`

export const linkApi = {
  context: (options?: RequestOptions) =>
    apiRequest<LinkContext>('GET', '/link', undefined, options),
  start: (body: StartLinkRequest) => apiRequest<AppleSession>('POST', '/apple/sessions', body),
  signInAgain: (accountId: string, body: SignInAgainRequest) =>
    apiRequest<AppleSession>('POST', `/accounts/${encodeURIComponent(accountId)}/sign-in`, body),
  session: (id: string, options?: RequestOptions) =>
    apiRequest<AppleSession>('GET', session(id), undefined, options),
  resend: (id: string) => apiRequest<AppleSession>('POST', `${session(id)}/code`),
  verify: (id: string, code: string) =>
    apiRequest<AppleSession>('POST', `${session(id)}/verify`, { code }),
  cancel: (id: string) => apiRequest<undefined>('DELETE', session(id)),
  create: (body: NewAccountRequest) => apiRequest<AccountDetail>('POST', '/accounts', body),
}

/** Whether this user may link, the people to choose from, the folders and the defaults. */
export function useLinkContext() {
  return useQuery({
    queryKey: linkKeys.context,
    queryFn: ({ signal }) => linkApi.context({ signal }),
    // The folders change as accounts are added.
    staleTime: 0,
  })
}

export function useStartLink() {
  return useMutation({ mutationFn: (body: StartLinkRequest) => linkApi.start(body) })
}

export function useSignInAgain(accountId: string) {
  return useMutation({
    mutationFn: (body: SignInAgainRequest) => linkApi.signInAgain(accountId, body),
  })
}

export function useResendCode() {
  return useMutation({ mutationFn: (id: string) => linkApi.resend(id) })
}

/** Sends the code. Signing in again renews the account at once, so everything showing it reloads. */
export function useVerifyCode() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ id, code }: { id: string; code: string }) => linkApi.verify(id, code),
    onSuccess: (session) => {
      if (session.accountId && session.state === 'verified') {
        invalidateAccounts(client, session.accountId)
      }
    },
  })
}

/** Drops a session the person walked away from; nothing to report if it is gone already. */
export function cancelAppleSession(id: string): void {
  linkApi.cancel(id).catch(() => undefined)
}

export function useCreateAccount() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: NewAccountRequest) => linkApi.create(body),
    onSuccess: (detail) => {
      client.setQueryData(accountKeys.detail(detail.id), detail)
      invalidateAccounts(client, detail.id)
      void client.invalidateQueries({ queryKey: linkKeys.context })
    },
  })
}
