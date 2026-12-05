import { ApiError } from './errors'
import type {
  AccountList,
  Attention,
  ChangePasswordRequest,
  Confirmation,
  CreateFirstAdminRequest,
  CurrentUser,
  NotificationChannel,
  NotificationChannelChange,
  NotificationChannelList,
  NotificationFilter,
  NotificationList,
  Preferences,
  Problem,
  RecoveryCodes,
  Session,
  SetupCodeRequest,
  SetupStatus,
  SignInRequest,
  TotpEnableRequest,
  TotpRequest,
  TotpSetup,
  VaultSummary,
  PasswordChanged,
} from './types'

/** Where the API lives; the website is served from the same origin. */
export const apiBase = '/api/v1'

type Method = 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE'

let csrfToken: string | null = null

/** The token sent as `X-CSRF-Token` with every state-changing request. */
export function setCsrfToken(token: string | null): void {
  csrfToken = token
}

/**
 * The user the page was made for (the `user.id` of the session it last
 * read), sent as `X-Session-User` with every request, so a request made for
 * someone the session no longer is gets `409 auth.user_changed` instead of
 * acting as someone else.
 */
let pageUser: string | null = null

/** Takes in a session the server answered: its CSRF token and its user. */
export function applySession(session: Session): Session {
  setCsrfToken(session.csrfToken)
  pageUser = session.user?.id ?? null
  changeReported = false
  return session
}

/** Forgets the session the page knew (tests, between cases). */
export function forgetSession(): void {
  csrfToken = null
  pageUser = null
  changeReported = false
}

/** The session became someone else: `args.name` is who it is now, `args.reason` why. */
export interface UserChange {
  name: string
  reason: string | null
}

type UserChangeListener = (change: UserChange) => void
const userChangeListeners = new Set<UserChangeListener>()
/** Reported once until the next session is taken in, however many requests find it. */
let changeReported = false

/** Called (once) when a request finds the session is someone else by now. */
export function onUserChanged(listener: UserChangeListener): () => void {
  userChangeListeners.add(listener)
  return () => userChangeListeners.delete(listener)
}

type Listener = (error: ApiError) => void
const restrictionCodes = new Set(['auth.password_change_required', 'auth.totp_enrollment_required'])
const unauthenticatedListeners = new Set<Listener>()

let reachable = true
const reachabilityListeners = new Set<() => void>()

function setReachable(value: boolean): void {
  if (reachable === value) return
  reachable = value
  for (const listener of reachabilityListeners) listener()
}

/** Whether the last request reached the server: false after a network failure, until one gets through. */
export function isReachable(): boolean {
  return reachable
}

/** Called when the server becomes unreachable or reachable again. */
export function onReachability(listener: () => void): () => void {
  reachabilityListeners.add(listener)
  return () => reachabilityListeners.delete(listener)
}

/**
 * Called when a request finds the session gone (401) or restricted (403 with
 * a restriction code), so the app reloads the session and shows what is due.
 */
export function onUnauthenticated(listener: Listener): () => void {
  unauthenticatedListeners.add(listener)
  return () => unauthenticatedListeners.delete(listener)
}

function isUnsafe(method: Method): boolean {
  return method !== 'GET'
}

async function readError(response: Response): Promise<ApiError> {
  const type = response.headers.get('content-type') ?? ''
  if (type.includes('json')) {
    try {
      const body = (await response.json()) as Partial<Problem>
      if (typeof body.code === 'string') {
        return new ApiError({ ...body, status: response.status, code: body.code })
      }
    } catch {
      // Fall through to a code by status.
    }
  }
  return new ApiError({
    status: response.status,
    code:
      response.status === 401
        ? 'auth.unauthenticated'
        : response.status === 503
          ? 'server.unavailable'
          : response.status >= 500
            ? 'server.error'
            : response.status === 404
              ? 'not_found'
              : 'validation.failed',
  })
}

export interface RequestOptions {
  signal?: AbortSignal
}

async function send<T>(
  method: Method,
  path: string,
  body?: unknown,
  options: RequestOptions = {},
  retried = false,
): Promise<T> {
  const headers: Record<string, string> = { Accept: 'application/json' }
  if (body !== undefined) headers['Content-Type'] = 'application/json'
  if (isUnsafe(method) && csrfToken) headers['X-CSRF-Token'] = csrfToken
  const sentAs = pageUser
  if (sentAs) headers['X-Session-User'] = sentAs

  let response: Response
  try {
    // Absolute, so it also works where fetch has no page to resolve against (tests).
    response = await fetch(new URL(`${apiBase}${path}`, window.location.href), {
      method,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      credentials: 'same-origin',
      cache: 'no-store',
      signal: options.signal,
    })
  } catch (error) {
    if (error instanceof DOMException && error.name === 'AbortError') throw error
    setReachable(false)
    throw new ApiError({ status: 0, code: 'network.unreachable' })
  }
  setReachable(true)

  if (!response.ok) {
    const error = await readError(response)
    if (error.code === 'csrf.invalid' && !retried) {
      // The session changed under us (signed in elsewhere, expired): fetch a fresh token once.
      await getSession(options)
      return send<T>(method, path, body, options, true)
    }
    if (error.status === 409 && error.code === 'auth.user_changed') {
      // Nothing was done; the page is someone else's by now. Not retried.
      // Not reported when the page has taken in the new session meanwhile.
      if (!changeReported && sentAs === pageUser) {
        changeReported = true
        const args = error.args as { name?: unknown; reason?: unknown }
        const change = {
          name: typeof args.name === 'string' ? args.name : '',
          reason: typeof args.reason === 'string' ? args.reason : null,
        }
        for (const listener of userChangeListeners) listener(change)
      }
      throw error
    }
    if (
      (error.status === 401 && error.code === 'auth.unauthenticated') ||
      (error.status === 403 && restrictionCodes.has(error.code))
    ) {
      // Signed out, or something must happen first: the session says what.
      for (const listener of unauthenticatedListeners) listener(error)
    }
    throw error
  }
  if (response.status === 204 || response.headers.get('content-length') === '0') {
    return undefined as T
  }
  return (await response.json()) as T
}

/**
 * A request to `/api/v1` with the CSRF token, the error body as `ApiError`,
 * and the session handling above. Each area's module (src/api/<area>.ts)
 * builds its calls on it.
 */
export function apiRequest<T>(
  method: Method,
  path: string,
  body?: unknown,
  options?: RequestOptions,
): Promise<T> {
  return send<T>(method, path, body, options)
}

function remember(session: Session): Session {
  return applySession(session)
}

async function getSession(options?: RequestOptions): Promise<Session> {
  return remember(await send<Session>('GET', '/session', undefined, options))
}

export const api = {
  session: {
    get: getSession,
    signIn: async (body: SignInRequest) => remember(await send<Session>('POST', '/session', body)),
    totp: async (body: TotpRequest) => remember(await send<Session>('POST', '/session/totp', body)),
    signOut: () => send<undefined>('DELETE', '/session'),
  },
  setup: {
    status: (options?: RequestOptions) => send<SetupStatus>('GET', '/setup', undefined, options),
    verifyCode: (body: SetupCodeRequest) => send<SetupStatus>('POST', '/setup/code', body),
    createAdmin: async (body: CreateFirstAdminRequest) =>
      remember(await send<Session>('POST', '/setup/admin', body)),
  },
  me: {
    get: (options?: RequestOptions) => send<CurrentUser>('GET', '/me', undefined, options),
    updatePreferences: (body: Partial<Preferences>) =>
      send<Preferences>('PATCH', '/me/preferences', body),
    changePassword: (body: ChangePasswordRequest) =>
      send<PasswordChanged>('POST', '/me/password', body),
    // A proof is needed when the session is not recent (403 auth.reauth_required): the
    // password, or a passkey (docs/api/passkeys.md).
    startTotp: (body?: Confirmation) => send<TotpSetup>('POST', '/me/totp/setup', body),
    enableTotp: (body: TotpEnableRequest) => send<RecoveryCodes>('POST', '/me/totp/enable', body),
    disableTotp: (body: Confirmation) => send<undefined>('POST', '/me/totp/disable', body),
    newRecoveryCodes: (body: Confirmation) =>
      send<RecoveryCodes>('POST', '/me/totp/recovery-codes', body),
    channels: (options?: RequestOptions) =>
      send<NotificationChannelList>('GET', '/me/notification-channels', undefined, options),
    updateChannel: (id: string, body: NotificationChannelChange) =>
      send<NotificationChannel>(
        'PATCH',
        `/me/notification-channels/${encodeURIComponent(id)}`,
        body,
      ),
  },
  notifications: {
    list: (filter: NotificationFilter, options?: RequestOptions) =>
      send<NotificationList>('GET', `/notifications?filter=${filter}`, undefined, options),
    markRead: (id: string) =>
      send<undefined>('POST', `/notifications/${encodeURIComponent(id)}/read`),
    markAllRead: () => send<undefined>('POST', '/notifications/read-all'),
  },
  accounts: {
    list: (options?: RequestOptions) => send<AccountList>('GET', '/accounts', undefined, options),
  },
  vault: {
    summary: (options?: RequestOptions) =>
      send<VaultSummary>('GET', '/vault/summary', undefined, options),
  },
  attention: {
    get: (options?: RequestOptions) => send<Attention>('GET', '/attention', undefined, options),
  },
}
