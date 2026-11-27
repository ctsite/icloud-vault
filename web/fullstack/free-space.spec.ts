/**
 * Freeing iCloud storage against the real server and the fake iCloud:
 * choosing, the three confirmations, the countdown, the run and its
 * result; a run stopped in the middle and the rest tried again; and a run
 * that iCloud answers busy, which ends with what it could not move.
 *
 * The stand-in's PNG screenshots (`--png`) are a kind that can be moved
 * (its other items include Live Photos, never offered yet). A pass-through
 * in front of it (standins/icloud-proxy.ts) holds or refuses the requests
 * that move photos, which the stand-in program cannot be told to do.
 */
import type { Page } from '@playwright/test'

import {
  admin,
  callApi,
  expect,
  linkAccount,
  scan,
  setUpServer,
  test,
  zhT,
  type LinkedAccount,
} from './fixtures'
import type { RunningServer } from './server'
import type { ICloudStandIn } from './standins/icloud'
import { startICloudProxy, type ICloudProxy } from './standins/icloud-proxy'

const freeTest = test.extend<{ icloudProxy: ICloudProxy }>({
  icloudProxy: async ({ icloud }, provide) => {
    const proxy = await startICloudProxy(icloud.env.ICV_TEST_ICLOUD_BASE)
    await provide(proxy)
    await proxy.stop()
  },
})

freeTest.use({
  icloudOptions: { items: 20, png: 420 },
  serverOptions: async ({ icloud, icloudProxy }, provide) => {
    await provide({ env: { ...icloud.env, ICV_TEST_ICLOUD_BASE: icloudProxy.url } })
  },
})

interface Run {
  id: string
  state: string
  outcome: string | null
  total: number
  moved: number
  retryOf: string | null
  notMoved: { reason: string; count: number; retryable: boolean }[]
}

interface Candidates {
  matching: { count: number; bytes: number }
  blocked: { unsupported: number }
}

const number = (n: number) => new Intl.NumberFormat('zh-TW').format(n)

/** A pattern for a text with numbers in its placeholders. */
function withNumbers(english: string, names: string[]): RegExp {
  const marker = '\u0000'
  const text = zhT(english, Object.fromEntries(names.map((name) => [name, marker])))
  return new RegExp(
    text
      .split(marker)
      .map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'))
      // The numbers, with the spaces the spacing rule puts beside them in Chinese.
      .join('\\s?[\\d,]+\\s?'),
  )
}

async function ready(page: Page, server: RunningServer, icloud: ICloudStandIn) {
  await setUpServer(page, server)
  return linkAccount(page, server, icloud, { name: "Ming's iCloud", folder: 'ming' })
}

async function candidates(page: Page, account: LinkedAccount, query: string) {
  const answer = await callApi<Candidates>(
    page,
    'GET',
    `/accounts/${account.id}/free-space/candidates?${query}&limit=1`,
  )
  expect(answer.status).toBe(200)
  return answer.body
}

/** The three confirmations, from the summary of what will happen to the countdown. */
async function confirm(page: Page, count: number) {
  await expect(
    page.getByRole('heading', {
      level: 1,
      name: zhT('{n} photos will leave iCloud', { n: number(count) }),
    }),
  ).toBeVisible()
  await page.getByRole('checkbox').check()
  await page.getByRole('button', { name: zhT('I understand, continue') }).click()
  await page.getByLabel(zhT('Number of photos to take out of iCloud')).fill(String(count))
  await page.getByRole('button', { name: zhT('Continue'), exact: true }).click()
  await page.getByLabel(zhT('Vault for iCloud password'), { exact: true }).fill(admin.password)
  await page.getByRole('button', { name: zhT('Verify and start the countdown') }).click()
}

/** Step 1 with every candidate chosen, then the three confirmations; the countdown shows. */
async function chooseAndConfirm(page: Page, count: number) {
  await expect(
    page.getByRole('heading', {
      name: zhT('{matching} match, {selected} selected', {
        matching: number(count),
        selected: number(count),
      }),
    }),
  ).toBeVisible()
  await page.getByRole('button', { name: zhT('Next: see what will happen') }).click()
  await confirm(page, count)
  await expect(page.getByRole('button', { name: zhT("Cancel, don't move them") })).toBeVisible()
}

async function lastRun(page: Page, account: LinkedAccount): Promise<Run> {
  const answer = await callApi<{ items: Run[] }>(
    page,
    'GET',
    `/free-space/runs?account=${account.id}`,
  )
  const [run] = answer.body.items
  if (!run) throw new Error('no run')
  return run
}

async function noticeCodes(page: Page): Promise<string[]> {
  const answer = await callApi<{ items: { code: string }[] }>(page, 'GET', '/notifications')
  return answer.body.items.map((item) => item.code)
}

freeTest(
  'chooses, confirms three times, counts down and moves the photos, as the server records it',
  async ({ page, server, icloud, icloudProxy: proxy }) => {
    freeTest.setTimeout(180_000)
    const account = await ready(page, server, icloud)
    const vaultBefore = await callApi<{ freedBytes: number; onlyInVaultCount: number }>(
      page,
      'GET',
      '/vault/summary',
    )
    // The default conditions: taken more than a year ago (the library's own photos).
    const offered = await candidates(page, account, 'taken=year')
    expect(offered.matching.count).toBeGreaterThan(0)
    expect(offered.blocked.unsupported).toBeGreaterThan(0)

    await page.goto(`/free-space?account=${account.id}`)
    await expect(
      page.getByRole('heading', { level: 1, name: zhT('Choose the photos to take out of iCloud') }),
    ).toBeVisible()
    // The kinds not offered yet are explained.
    await expect(page.getByText(new RegExp(`^${zhT('Live Photos')}`)).first()).toBeVisible()
    await scan(page)
    await chooseAndConfirm(page, offered.matching.count)

    // Ten seconds of countdown, then the batches; the result says how many moved.
    await expect(
      page.getByRole('heading', {
        level: 1,
        name: zhT("Moved {n} photos to iCloud's Recently Deleted", {
          n: number(offered.matching.count),
        }),
      }),
    ).toBeVisible({ timeout: 60_000 })
    await scan(page)
    const run = await lastRun(page, account)
    expect(run).toMatchObject({ state: 'finished', outcome: 'done', moved: offered.matching.count })
    expect(proxy.modifyRequests().passed).toBeGreaterThan(0)

    // The vault keeps them: its figures grow, and they are no longer offered.
    const vaultAfter = await callApi<{ freedBytes: number; onlyInVaultCount: number }>(
      page,
      'GET',
      '/vault/summary',
    )
    expect(vaultAfter.body.onlyInVaultCount - vaultBefore.body.onlyInVaultCount).toBe(
      offered.matching.count,
    )
    expect(vaultAfter.body.freedBytes).toBeGreaterThan(vaultBefore.body.freedBytes)
    expect((await candidates(page, account, 'taken=year')).matching.count).toBe(0)

    // The owner is told, and the audit log says who freed how many.
    expect(await noticeCodes(page)).toContain('free_space.finished')
    const audit = await callApi<{ items: { action: string }[] }>(page, 'GET', '/audit?limit=20')
    expect(audit.body.items.map((entry) => entry.action)).toContain('free_space.run')
  },
)

freeTest(
  'a run stopped in the middle ends after its batch; the rest is tried again',
  async ({ page, server, icloud, icloudProxy: proxy, api }) => {
    freeTest.setTimeout(240_000)
    const account = await ready(page, server, icloud)
    // Everything that can be chosen: more than two batches of 200.
    const offered = await candidates(page, account, 'taken=range')
    expect(offered.matching.count).toBeGreaterThan(400)
    proxy.delayModify(3_000)

    await page.goto(`/free-space?account=${account.id}`)
    // Custom dates with no end: everything that can be chosen (the screenshots are dated later).
    await page.getByRole('radio', { name: zhT('Custom', {}, 'dates') }).click()
    await page.getByLabel(zhT('To', {}, 'date'), { exact: true }).fill('')
    await chooseAndConfirm(page, offered.matching.count)

    // While a run counts down or moves, the account cannot turn mirror mode on.
    api.expect('409 PATCH /api/v1/accounts/')
    const mirror = await callApi(page, 'PATCH', `/accounts/${account.id}`, {
      policy: { mode: 'mirror', mirrorAfterDays: 7 },
      confirmMirror: true,
    })
    expect(mirror.status).toBe(409)
    expect(mirror.body).toMatchObject({ code: 'account.freeing_space' })

    // The first batch is held on its way to iCloud: stop now.
    const stop = page.getByRole('button', { name: zhT('Stop'), exact: true })
    await expect(stop).toBeVisible({ timeout: 30_000 })
    await stop.click()
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(
      withNumbers('Moved {moved}; {left} were not moved', ['moved', 'left']),
      { timeout: 60_000 },
    )
    const stopped = await lastRun(page, account)
    expect(stopped.outcome).toBe('partial')
    const rest = stopped.notMoved.find((row) => row.reason === 'stopped')
    expect(rest?.retryable).toBe(true)
    expect(stopped.moved).toBeGreaterThan(0)
    expect(stopped.moved).toBeLessThan(stopped.total)
    const left = rest?.count ?? 0
    await expect(
      page.getByText(zhT('{n} photos: you stopped the run', { n: number(left) })),
    ).toBeVisible()
    await scan(page)

    // Try the rest again: the same three confirmations, for what is left.
    proxy.delayModify(0)
    await page
      .getByRole('button', { name: zhT('Try the remaining {n} again', { n: number(left) }) })
      .click()
    await confirm(page, left)
    // The new run names the one it tries again, and moves what that one left.
    await expect
      .poll(
        async () => {
          const run = await lastRun(page, account)
          return run.retryOf === stopped.id ? run.state : 'not started'
        },
        { timeout: 90_000, intervals: [1_000] },
      )
      .toBe('finished')
    const retried = await lastRun(page, account)
    expect(retried).toMatchObject({ retryOf: stopped.id, outcome: 'done', moved: left })
  },
)

freeTest(
  'a run iCloud answers busy ends with what it could not move, and the owner is told',
  async ({ page, server, icloud, icloudProxy: proxy }) => {
    freeTest.setTimeout(180_000)
    const account = await ready(page, server, icloud)
    const offered = await candidates(page, account, 'taken=range')
    // The first batch goes through; from the second on, iCloud asks to wait two minutes.
    proxy.busyFrom(2)

    await page.goto(`/free-space?account=${account.id}`)
    // Custom dates with no end: everything that can be chosen (the screenshots are dated later).
    await page.getByRole('radio', { name: zhT('Custom', {}, 'dates') }).click()
    await page.getByLabel(zhT('To', {}, 'date'), { exact: true }).fill('')
    await chooseAndConfirm(page, offered.matching.count)
    await expect(
      page.getByText(withNumbers('{n} photos: iCloud kept answering busy', ['n'])),
    ).toBeVisible({ timeout: 90_000 })
    const run = await lastRun(page, account)
    expect(run.outcome).toBe('partial')
    expect(run.moved).toBeGreaterThan(0)
    expect(run.notMoved.find((row) => row.reason === 'busy')).toMatchObject({ retryable: true })
    await scan(page)
    expect(await noticeCodes(page)).toContain('free_space.partial')
  },
)
