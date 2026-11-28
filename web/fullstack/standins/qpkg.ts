/**
 * A stand-in for the QNAP package's manager (docs/package-manager-protocol.md,
 * "Port changes"), for the full-stack tests: it answers the server's
 * questions about the ports and, when told to go on, does what the package
 * does to the container through `recreate` (the test stops the real server
 * and starts it again with the new ports, or with the old ones for a
 * rollback). The server reaches it through `ICV_QPKG_MANAGER_URL` with
 * `ICV_QPKG_TOKEN`.
 */
import { serve, type Recorded, type Reply, type StandIn } from './http'

export interface ManagerPorts {
  httpPort: number
  httpsPort: number
  nasHttpPort: number | null
  nasHttpsPort: number | null
}

interface Job {
  id: string
  state: 'ready' | 'running' | 'succeeded' | 'rolled_back' | 'failed' | 'cancelled'
  step: string | null
  from: ManagerPorts
  to: ManagerPorts
  stoppedAt: string | null
  restartedAt: string | null
  failure: Record<string, unknown> | null
  log: string[]
}

export interface ManagerStandIn extends StandIn {
  /** The base URL the server is given. */
  base: string
  token: string
  ports: ManagerPorts
  jobs: Job[]
  /**
   * Creates the container again: given the ports it should listen on, it
   * stops the server and starts it with them. A rollback passes the old ones.
   */
  recreate: (ports: ManagerPorts) => Promise<void>
  /** The next change is switched back, as when another program took the port meanwhile. */
  failNext: (failure: Record<string, unknown>) => void
}

const now = () => new Date().toISOString().replace(/\.\d+Z$/, 'Z')

/** Starts the stand-in on the NAS's address, both sides of each port the same number. */
export async function startManager(httpPort: number, httpsPort: number): Promise<ManagerStandIn> {
  let failure: Record<string, unknown> | null = null
  const state = {
    token: 'a shared secret of the full-stack tests',
    ports: {
      httpPort,
      httpsPort,
      nasHttpPort: httpPort,
      nasHttpsPort: httpsPort,
    } as ManagerPorts,
    jobs: [] as Job[],
    recreate: (_ports: ManagerPorts): Promise<void> => Promise.resolve(),
  }
  const after = (http: number, https: number): ManagerPorts => {
    const p = state.ports
    return {
      httpPort: http,
      httpsPort: https,
      nasHttpPort: p.nasHttpPort === p.httpPort ? http : p.nasHttpPort,
      nasHttpsPort: p.nasHttpsPort === p.httpsPort ? https : p.nasHttpsPort,
    }
  }
  const run = async (job: Job) => {
    job.step = 'stop'
    job.stoppedAt = now()
    job.log.push(`${now()} Stopped the container`)
    job.step = 'start'
    const failed = failure
    failure = null
    try {
      if (failed) {
        // The new container does not come up: the old one comes back.
        await state.recreate(job.from)
        job.state = 'rolled_back'
        job.step = 'rollback'
        job.failure = failed
        job.log.push(`${now()} Put the old container back`)
      } else {
        await state.recreate(job.to)
        state.ports = job.to
        job.state = 'succeeded'
        job.step = 'verify'
        job.log.push(`${now()} The new container is healthy`)
      }
    } catch (error) {
      job.state = 'failed'
      job.failure = { reason: 'unknown' }
      job.log.push(`${now()} ${String(error)}`)
    }
    job.restartedAt = now()
  }
  const handle = (r: Recorded): Reply => {
    if (r.headers.authorization !== `Bearer ${state.token}`) {
      return { status: 401, body: { code: 'unauthorized' } }
    }
    const path = r.path.replace(/^\/api\/service\/v1/, '')
    const body = r.body ? (JSON.parse(r.body) as Record<string, unknown>) : {}
    const parts = path.split('/').filter(Boolean)
    if (r.method === 'GET' && path === '/info') {
      return {
        status: 200,
        body: {
          protocol: 1,
          manager: '0.2.0',
          supportedImages: '>=0.1.0, <1.0.0',
          capabilities: ['ports'],
        },
      }
    }
    if (r.method === 'GET' && path === '/network') {
      return {
        status: 200,
        body: {
          mode: 'nas',
          addressing: null,
          ...state.ports,
          minPort: 1,
          maxPort: 65535,
          minNasPort: 1024,
        },
      }
    }
    const http = Number(body.httpPort)
    const https = Number(body.httpsPort)
    if (r.method === 'POST' && path === '/network/ports/check') {
      const problems: Record<string, unknown> = {}
      if (http === https) problems.httpsPort = { code: 'same' }
      const to = after(http, https)
      return {
        status: 200,
        body: {
          ok: Object.keys(problems).length === 0,
          problems,
          result: {
            ...to,
            addressChanges:
              to.nasHttpPort !== state.ports.nasHttpPort ||
              to.nasHttpsPort !== state.ports.nasHttpsPort,
          },
        },
      }
    }
    if (r.method === 'POST' && path === '/network/ports') {
      if (state.jobs.some((j) => j.state === 'ready' || j.state === 'running')) {
        return { status: 409, body: { code: 'busy' } }
      }
      if (http === state.ports.httpPort && https === state.ports.httpsPort) {
        return { status: 409, body: { code: 'unchanged' } }
      }
      const job: Job = {
        id: String(body.id),
        state: 'ready',
        step: null,
        from: { ...state.ports },
        to: after(http, https),
        stoppedAt: null,
        restartedAt: null,
        failure: null,
        log: [`${now()} Checked the new ports: free`],
      }
      state.jobs.push(job)
      return { status: 202, body: job }
    }
    const job =
      parts[0] === 'network' && parts[1] === 'ports'
        ? state.jobs.find((j) => j.id === parts[2])
        : undefined
    if (r.method === 'POST' && parts[3] === 'proceed') {
      if (!job) return { status: 404, body: { code: 'not_found' } }
      if (job.state !== 'ready') return { status: 409, body: { code: 'wrong_state' } }
      job.state = 'running'
      job.step = 'check'
      // The answer goes first; the container is replaced afterwards.
      setTimeout(() => void run(job), 200)
      return { status: 202, body: job }
    }
    if (r.method === 'GET' && parts.length === 3 && job) return { status: 200, body: job }
    if (r.method === 'DELETE' && job) {
      if (job.state !== 'ready') return { status: 409, body: { code: 'wrong_state' } }
      job.state = 'cancelled'
      return { status: 200, body: job }
    }
    return { status: 404, body: { code: 'not_found' } }
  }
  const standIn = await serve(handle)
  return {
    ...standIn,
    base: `${standIn.url}/api/service/v1`,
    token: state.token,
    get ports() {
      return state.ports
    },
    jobs: state.jobs,
    set recreate(f: (ports: ManagerPorts) => Promise<void>) {
      state.recreate = f
    },
    get recreate() {
      return state.recreate
    },
    failNext: (f) => {
      failure = f
    },
  }
}
