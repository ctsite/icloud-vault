/**
 * Small stand-ins for the services the server talks to, each on a free
 * loopback port: an ntfy server, the QNAP package's manager (only what an
 * upgrade asks first), and the first step of Apple's sign-in service.
 */
import { serve, type Recorded, type Reply, type StandIn } from './http'

// ---------------------------------------------------------------- ntfy

export interface NtfyMessage {
  topic: string
  title: string
  priority: string
  tags: string
  body: string
  authorization: string | undefined
}

export interface NtfyStandIn extends StandIn {
  /** The messages it accepted or refused, oldest first. */
  messages: () => NtfyMessage[]
  /** Answer every message with this status from now on (200: accept). */
  answerWith: (status: number) => void
}

/** An ntfy server: a message is a `POST /<topic>` of its text, the title in a header. */
export async function startNtfy(): Promise<NtfyStandIn> {
  let status = 200
  const standIn = await serve((request) => {
    const topic = request.path.slice(1)
    if (request.method !== 'POST' || !/^[A-Za-z0-9_-]{1,64}$/.test(topic)) {
      return { status: 404, body: { code: 40401, http: 404, error: 'page not found' } }
    }
    if (status !== 200) return { status, body: { code: status * 100, http: status, error: 'no' } }
    return {
      status: 200,
      body: {
        id: `m${standIn.requests.length}`,
        time: Math.floor(Date.now() / 1000),
        event: 'message',
        topic,
        message: request.body,
      },
    }
  })
  const header = (r: Recorded, name: string) => {
    const value = r.headers[name]
    return Array.isArray(value) ? value.join(', ') : (value ?? '')
  }
  return {
    ...standIn,
    messages: () =>
      standIn.requests
        .filter((r) => r.method === 'POST')
        .map((r) => ({
          topic: r.path.slice(1),
          title: header(r, 'title'),
          priority: header(r, 'priority'),
          tags: header(r, 'tags'),
          body: r.body,
          authorization: r.headers.authorization,
        })),
    answerWith: (next) => {
      status = next
    },
  }
}

// ------------------------------------------------- the package's manager

export interface ManagerStandIn extends StandIn {
  token: string
}

/**
 * The QNAP package's manager as far as an upgrade asks before it starts
 * (`GET /info`): its own version and the image versions it can run. The
 * server reaches it through `ICV_QPKG_MANAGER_URL` and `ICV_QPKG_TOKEN`.
 */
export async function startManager(info: {
  manager: string
  supportedImages: string
}): Promise<ManagerStandIn> {
  const token = 'stand-in-manager-token'
  const standIn = await serve((request): Reply => {
    if (request.headers.authorization !== `Bearer ${token}`) {
      return { status: 401, body: { code: 'unauthorized' } }
    }
    if (request.method === 'GET' && request.path === '/info') {
      return { status: 200, body: { protocol: 1, ...info } }
    }
    return { status: 404, body: { code: 'not_found' } }
  })
  return { ...standIn, token }
}

// ---------------------------------------------------------------- Apple

/**
 * How the first step of Apple's sign-in (`signin/init`) answers. The
 * server decides these by the status and Apple's service error alone, so
 * no SRP is needed: a wrong password, a locked Apple ID, throttling, or an
 * outage.
 */
export type AppleRefusal = 'wrong-password' | 'locked' | 'throttled' | 'unavailable'

export interface AppleStandIn extends StandIn {
  refuseWith: (refusal: AppleRefusal) => void
  /** The `signin/init` requests, i.e. the SRP attempts. */
  signIns: () => Recorded[]
}

/** Apple's sign-in service on the address of `ICV_TEST_ICLOUD_BASE`, refusing every sign-in. */
export async function startApple(): Promise<AppleStandIn> {
  let refusal: AppleRefusal = 'unavailable'
  const init = (r: Recorded) => r.method === 'POST' && r.path === '/appleauth/auth/signin/init'
  const standIn = await serve((request): Reply => {
    if (!init(request)) return { status: 404, body: {} }
    switch (refusal) {
      case 'wrong-password':
        return {
          status: 401,
          body: { serviceErrors: [{ code: '-20101', message: 'Check the account information.' }] },
        }
      case 'locked':
        return {
          status: 403,
          body: { serviceErrors: [{ code: '-20209', message: 'This Apple ID is locked.' }] },
        }
      case 'throttled':
        return { status: 503, headers: { 'retry-after': '600' }, body: {} }
      case 'unavailable':
        return { status: 500, body: {} }
    }
  })
  return {
    ...standIn,
    refuseWith: (next) => {
      refusal = next
    },
    signIns: () => standIn.requests.filter(init),
  }
}
