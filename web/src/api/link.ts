/**
 * Linking an iCloud account and signing in to Apple again: calls and queries
 * (docs/api/link.md).
 */
import { keepPreviousData, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'

import { accountKeys, invalidateAccounts } from './accounts'
import { apiRequest, type RequestOptions } from './client'
import type {
  AccountDetail,
  AppleSession,
  LayoutPreview,
  LayoutPreviewRequest,
  LinkContext,
  LinkFolderCheck,
  NewAccountRequest,
  SignInAgainRequest,
  StartLinkRequest,
} from './types'

export const linkKeys = {
  context: ['link', 'context'] as const,
}

const session = (id: string) => `/apple/sessions/${encodeURIComponent(id)}`

/**
 * Sign-ins being dropped. A new one waits for them: the server allows one
 * sign-in per Apple ID at a time (`409 link.in_progress`), so going back and
 * signing in again must not overtake the drop of the one before.
 */
let dropping: Promise<void> = Promise.resolve()

export const linkApi = {
  context: (options?: RequestOptions) =>
    apiRequest<LinkContext>('GET', '/link', undefined, options),
  start: async (body: StartLinkRequest) => {
    await dropping
    return apiRequest<AppleSession>('POST', '/apple/sessions', body)
  },
  signInAgain: async (accountId: string, body: SignInAgainRequest) => {
    await dropping
    return apiRequest<AppleSession>(
      'POST',
      `/accounts/${encodeURIComponent(accountId)}/sign-in`,
      body,
    )
  },
  session: (id: string, options?: RequestOptions) =>
    apiRequest<AppleSession>('GET', session(id), undefined, options),
  resend: (id: string) => apiRequest<AppleSession>('POST', `${session(id)}/code`),
  verify: (id: string, code: string) =>
    apiRequest<AppleSession>('POST', `${session(id)}/verify`, { code }),
  cancel: (id: string) => apiRequest<undefined>('DELETE', session(id)),
  create: (body: NewAccountRequest) => apiRequest<AccountDetail>('POST', '/accounts', body),
  layoutPreview: (body: LayoutPreviewRequest, options?: RequestOptions) =>
    apiRequest<LayoutPreview>('POST', '/accounts/layout-preview', body, options),
  folder: (
    query: { session: string; ownerId: string; folder?: string | null },
    options?: RequestOptions,
  ) => {
    const params = new URLSearchParams({ session: query.session, ownerId: query.ownerId })
    if (query.folder) params.set('folder', query.folder)
    return apiRequest<LinkFolderCheck>(
      'GET',
      `/link/folder?${params.toString()}`,
      undefined,
      options,
    )
  },
}

/** The query of one account folder check (null folder: the owner's default). */
export function linkFolderQuery(session: string, ownerId: string, folder: string | null) {
  return {
    queryKey: ['link', 'folder', session, ownerId, folder] as const,
    queryFn: ({ signal }: { signal: AbortSignal }) =>
      linkApi.folder({ session, ownerId, folder }, { signal }),
    staleTime: 10_000,
    retry: false,
  }
}

/**
 * The owner's default account folder for the Apple ID signed in, and the
 * check of the folder typed (null: the default), as the server sees it.
 * The answer before stays while the next one loads.
 */
export function useLinkFolder(
  session: string | null,
  ownerId: string | null,
  folder: string | null,
) {
  return useQuery({
    ...linkFolderQuery(session ?? '', ownerId ?? '', folder),
    enabled: !!session && !!ownerId,
    placeholderData: keepPreviousData,
  })
}

/**
 * Where example files would go with a layout, as the server places them
 * (null: nothing to ask). The examples before stay while new ones load.
 */
export function useLayoutPreview(template: string | null, accountFolder: string) {
  return useQuery({
    queryKey: ['link', 'layout', template, accountFolder] as const,
    queryFn: ({ signal }) =>
      linkApi.layoutPreview(
        { template: template ?? '', ...(accountFolder ? { accountFolder } : {}) },
        { signal },
      ),
    enabled: template !== null,
    placeholderData: keepPreviousData,
    staleTime: Infinity,
    retry: false,
  })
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

/**
 * Signs an account in again. When the answer is `verified` at once (the
 * stored web session or Apple's trust was enough) the account is renewed
 * already, so everything showing it reloads.
 */
export function useSignInAgain(accountId: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: SignInAgainRequest) => linkApi.signInAgain(accountId, body),
    onSuccess: (session) => {
      if (session.state === 'verified') invalidateAccounts(client, accountId)
    },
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

/**
 * Drops a session the person walked away from; nothing to report if it is
 * gone already. A new sign-in waits until this is done.
 */
export function cancelAppleSession(id: string): Promise<void> {
  if (!id) return dropping
  const drop = linkApi.cancel(id).then(
    () => undefined,
    () => undefined,
  )
  dropping = Promise.all([dropping, drop]).then(() => undefined)
  return drop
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
