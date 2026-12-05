import type { Page } from '@playwright/test'

import type { AppleRefusal } from './standins/services'

import {
  accountId,
  callApi,
  createUserViaApi,
  expect,
  scan,
  seedAccounts,
  serverText,
  setUpServer,
  signOutViaApi,
  test,
  zhT,
} from './fixtures'

const hua = { name: "Hua's iCloud", appleId: 'hua.wang@example.com', folder: 'hua' }

const huaUser = {
  username: 'hua',
  displayName: 'Hua Wang',
  role: 'user' as const,
  password: 'hua has a long password too',
}

// Apple's sign-in service is a stand-in that refuses every sign-in at its
// first step, as the test chooses; one account is linked already.
test.use({
  serverOptions: async ({ apple }, provide) => {
    await provide({ env: { ICV_TEST_ICLOUD_BASE: apple.url }, prepare: seedAccounts(hua) })
  },
})

function heading(page: Page, english: string) {
  return page.getByRole('heading', { level: 1, name: zhT(english) })
}

async function signInStep(page: Page, appleId: string, password: string) {
  await page.getByLabel(zhT('Apple ID'), { exact: true }).fill(appleId)
  await page.getByLabel(zhT('Password'), { exact: true }).fill(password)
  await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
}

async function signIn(page: Page, username: string, password: string) {
  await page.goto('/login')
  await page.getByLabel(zhT('User name')).fill(username)
  await page.getByLabel(zhT('Password'), { exact: true }).fill(password)
  await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
  await expect(page).not.toHaveURL(/\/login/)
}

test("linking: Apple's refusals before the code say why, and the step stays", async ({
  page,
  server,
  apple,
  api,
}) => {
  api.expect(
    '422 POST /api/v1/apple/sessions validation.failed password=apple.wrong_password',
    '409 POST /api/v1/apple/sessions apple.account_locked',
    '429 POST /api/v1/apple/sessions apple.throttled',
    '502 POST /api/v1/apple/sessions apple.unavailable',
    '409 POST /api/v1/apple/sessions apple.already_linked',
  )
  await setUpServer(page, server)
  await page.goto('/link')
  await expect(heading(page, 'Before you start')).toBeVisible()
  await page.getByRole('button', { name: zhT('Next', {}, 'step'), exact: true }).click()
  await expect(heading(page, 'Sign in to Apple')).toBeVisible()
  await scan(page)

  // Each Apple ID once (the server also limits tries per Apple ID).
  const cases: [AppleRefusal, string, string, Record<string, number>?][] = [
    [
      'wrong-password',
      'mei.wrong@example.com',
      "Apple didn't accept this Apple ID and password. Check them by signing in at icloud.com, then try again.",
    ],
    [
      'locked',
      'mei.locked@example.com',
      'Apple has locked this Apple ID for security. Unlock it at iforgot.apple.com, then try again.',
    ],
    [
      'throttled',
      'mei.busy@example.com',
      'Apple is limiting sign-ins for this Apple ID. Wait {minutes} minutes before trying again; trying sooner can lock it.',
      { minutes: 10 },
    ],
    [
      'unavailable',
      'mei.down@example.com',
      "Apple's sign-in service didn't answer. Try again in a few minutes.",
    ],
  ]
  for (const [refusal, appleId, message, vars] of cases) {
    apple.refuseWith(refusal)
    const before = apple.signIns().length
    await signInStep(page, appleId, 'a password Apple will refuse')
    await expect(page.getByText(serverText(message, vars), { exact: true })).toBeVisible()
    await expect(heading(page, 'Sign in to Apple')).toBeVisible()
    // One SRP attempt for this Apple ID, and the password never sent as it is.
    const tries = apple.signIns().slice(before)
    expect(tries).toHaveLength(1)
    expect(JSON.parse(tries[0]?.body ?? '{}')).toMatchObject({ accountName: appleId })
    expect(tries[0]?.body).not.toContain('a password Apple will refuse')
  }
  await scan(page)

  // An Apple ID linked already is refused here, without asking Apple.
  const before = apple.signIns().length
  await signInStep(page, hua.appleId, 'any password')
  await expect(
    page.getByText(zhT('This Apple ID is already linked as {account}.', { account: hua.name })),
  ).toBeVisible()
  expect(apple.signIns().length).toBe(before)
})

test('signing in again: the password is asked for, and Apple refusing it is said', async ({
  page,
  server,
  apple,
  api,
}) => {
  api.expect('422 POST /api/v1/accounts/1/sign-in validation.failed password=apple.wrong_password')
  await setUpServer(page, server)
  const id = await accountId(page, hua.name)
  apple.refuseWith('wrong-password')
  await page.goto(`/settings/accounts/${id}`)
  await page
    .getByRole('link', { name: zhT('Sign in again'), exact: true })
    .first()
    .click()
  await expect(page).toHaveURL(new RegExp(`/accounts/${id}/verify`))
  await expect(page.getByText(hua.appleId).first()).toBeVisible()
  await scan(page)
  // No password is stored: it is asked for.
  const password = page.getByLabel(zhT('Apple ID password'), { exact: true })
  await password.fill('not what Apple has')
  await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
  await expect(
    page.getByText(
      serverText(
        "Apple didn't accept this Apple ID and password. Check them by signing in at icloud.com, then try again.",
      ),
    ),
  ).toBeVisible()
  expect(apple.signIns()).toHaveLength(1)
  expect(JSON.parse(apple.signIns()[0]?.body ?? '{}')).toMatchObject({ accountName: hua.appleId })
  await scan(page)
})

test('a sign-in the server no longer has is refused as expired', async ({ page, server }) => {
  await setUpServer(page, server)
  const gone = await callApi<{ code: string }>(page, 'GET', '/apple/sessions/as_not_a_session')
  expect(gone.status).toBe(410)
  expect(gone.body.code).toBe('link.session_expired')
  const create = await callApi<{ code: string }>(page, 'POST', '/accounts', {
    session: 'as_not_a_session',
    name: 'Mei',
    ownerId: '1',
    accountFolder: `${server.backups}/mei`,
  })
  expect(create.status).toBe(410)
  expect(create.body.code).toBe('link.session_expired')
  // Dropping it is quiet.
  expect((await callApi(page, 'DELETE', '/apple/sessions/as_not_a_session')).status).toBe(204)
})

test('when only administrators may link, a user is told so and the API refuses', async ({
  page,
  server,
  apple,
}) => {
  await setUpServer(page, server)
  expect((await callApi(page, 'PATCH', '/settings', { usersMayLinkAccounts: false })).status).toBe(
    200,
  )
  await createUserViaApi(page, huaUser)
  await signOutViaApi(page)
  await signIn(page, huaUser.username, huaUser.password)
  await page.goto('/link')
  await expect(heading(page, 'Linking iCloud accounts is turned off')).toBeVisible()
  await expect(
    page.getByText(
      zhT(
        'Only administrators can link iCloud accounts on this site. Ask an administrator to add yours.',
      ),
    ),
  ).toBeVisible()
  await scan(page)
  const refused = await callApi<{ code: string }>(page, 'POST', '/apple/sessions', {
    appleId: 'hua.second@example.com',
    password: 'whatever it is',
    realm: 'global',
  })
  expect(refused.status).toBe(403)
  expect(refused.body.code).toBe('link.not_allowed')
  expect(apple.signIns()).toHaveLength(0)
})
