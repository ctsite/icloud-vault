import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

import type { Locator, Page } from '@playwright/test'

import {
  accountId,
  admin,
  callApi,
  createUserViaApi,
  expect,
  scan,
  seedAccounts,
  serverText,
  setUpServer,
  signOutViaApi,
  test,
  userId,
  zhT,
} from './fixtures'

/** A text as a regular expression that matches it literally. */
function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

const hua = { name: "Hua's iCloud", appleId: 'hua.wang@example.com', folder: 'hua' }
const ming = { name: "Ming's iCloud", appleId: 'ming.wang@example.com', folder: 'ming' }

const huaUser = {
  username: 'hua',
  displayName: 'Hua Wang',
  role: 'user' as const,
  password: 'hua has a long password too',
}
const meilingUser = {
  username: 'meiling',
  displayName: 'Meiling Chen',
  role: 'user' as const,
  password: 'meiling keeps a long one',
}
const qiangUser = {
  username: 'qiang',
  displayName: 'Qiang Wang',
  role: 'user' as const,
  password: 'qiang also has a sentence',
}

interface Detail {
  name: string
  owner: { displayName: string } | null
  viewers: { displayName: string }[]
  access: string
  status: string
  policy: { mode: string; mirrorAfterDays: number }
  schedule: { enabled: boolean; everyMinutes: number | null; windows: unknown[] }
  versions: Record<string, boolean>
  filters: { albums: string[]; from: string | null; to: string | null }
  backupFolder: { path: string }
}

function region(page: Page, name: string): Locator {
  return page.getByRole('region', { name, exact: true }).first()
}

function row(page: Page, appleId: string): Locator {
  return page.locator('tr, li').filter({ hasText: appleId })
}

async function detail(page: Page, id: string): Promise<Detail> {
  const answer = await callApi<Detail>(page, 'GET', `/accounts/${id}`)
  expect(answer.status).toBe(200)
  return answer.body
}

async function signIn(page: Page, username: string, password: string) {
  await page.goto('/login')
  await page.getByLabel(zhT('User name')).fill(username)
  await page.getByLabel(zhT('Password'), { exact: true }).fill(password)
  await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
  await expect(page).not.toHaveURL(/\/login/)
}

// Two accounts added from the command line: owned by the super
// administrator once setup is done, never signed in to Apple (so they need
// signing in), never synced.
test.use({ serverOptions: { prepare: seedAccounts(hua, ming) } })

test('the list and an account as the super administrator', async ({ page, server }) => {
  await setUpServer(page, server)
  await page.goto('/settings/accounts')
  await expect(page.getByRole('heading', { level: 1, name: zhT('iCloud accounts') })).toBeVisible()
  for (const account of [hua, ming]) {
    const line = row(page, account.appleId)
    await expect(line).toContainText(account.name)
    await expect(line).toContainText(zhT('Needs sign-in', {}, 'status'))
    await expect(line).toContainText(admin.displayName)
  }
  await scan(page)

  // The filter keeps what needs attention.
  await page.getByRole('radio', { name: new RegExp(zhT('Needs attention', {}, 'filter')) }).click()
  await expect(row(page, '@example.com')).toHaveCount(2)
  const search = page.getByRole('searchbox', { name: zhT('Search iCloud accounts') })
  await search.fill('hua')
  await expect(row(page, '@example.com')).toHaveCount(1)

  // The account: why it waits, the way out, its folder.
  await row(page, hua.appleId).getByRole('link', { name: hua.name }).first().click()
  await expect(page.getByRole('heading', { level: 1, name: hua.name })).toBeVisible()
  const id = await accountId(page, hua.name)
  await expect(page).toHaveURL(new RegExp(`/settings/accounts/${id}`))
  await expect(
    page.getByRole('link', { name: zhT('Sign in again'), exact: true }).first(),
  ).toHaveAttribute('href', `/accounts/${id}/verify`)
  await page.getByRole('tab', { name: zhT('Sign-in and schedule') }).click()
  await expect(region(page, zhT('Apple sign-in'))).toContainText(zhT('Expired', {}, 'trust'))
  await page.getByRole('tab', { name: zhT('Photos', {}, 'account') }).click()
  await expect(region(page, zhT('Where it backs up'))).toContainText(
    join(server.backups, hua.folder, 'photos'),
  )
  await scan(page)
})

test('its settings: schedule, sync mode, versions, filters and name, kept by the server', async ({
  page,
  server,
}) => {
  await setUpServer(page, server)
  const id = await accountId(page, hua.name)
  await page.goto(`/settings/accounts/${id}/sign-in`)
  await expect(page.getByRole('heading', { level: 1, name: hua.name })).toBeVisible()

  // Schedule: once a day, between two and six.
  const schedule = region(page, zhT('Schedule'))
  await schedule.getByRole('button', { name: zhT('Change', {}, 'schedule') }).click()
  const scheduleDialog = page.getByRole('dialog', { name: zhT('Schedule') })
  await scheduleDialog.getByRole('combobox', { name: zhT('How often') }).click()
  await page.getByRole('option', { name: zhT('Once a day'), exact: true }).click()
  await scheduleDialog
    .getByRole('switch', { name: new RegExp(zhT('Only at certain hours')) })
    .click()
  await scheduleDialog.getByLabel(zhT('From', {}, 'time')).fill('02:00')
  await scheduleDialog.getByLabel(zhT('To', {}, 'time')).fill('06:00')
  await scheduleDialog.getByRole('button', { name: zhT('Save') }).click()
  await expect(page.getByText(zhT('The schedule was saved.'), { exact: true })).toBeVisible()
  await expect(schedule).toContainText(
    zhT('{frequency}, between {start} and {end}', {
      frequency: zhT('Once a day'),
      start: '02:00',
      end: '06:00',
    }),
  )
  expect((await detail(page, id)).schedule).toMatchObject({
    enabled: true,
    everyMinutes: 1440,
    windows: [{ start: '02:00', end: '06:00' }],
  })

  // Mirror mode only deliberately, then back to vault mode, on the photos tab.
  await page.getByRole('tab', { name: zhT('Photos', {}, 'account') }).click()
  const mode = region(page, zhT('Sync mode'))
  await mode.getByRole('button', { name: zhT('Change', {}, 'mode') }).click()
  const modeDialog = page.getByRole('dialog', { name: zhT('Sync mode') })
  await modeDialog.getByRole('radio', { name: new RegExp(zhT('Mirror', {}, 'mode')) }).check()
  const turnOn = modeDialog.getByRole('button', { name: zhT('Turn on mirror mode') })
  await expect(turnOn).toBeDisabled()
  await modeDialog
    .getByLabel(zhT('I understand that photos deleted in iCloud will be deleted here too.'))
    .check()
  await turnOn.click()
  await expect(
    page.getByText(zhT('{name} is in mirror mode now.', { name: hua.name }), { exact: true }),
  ).toBeVisible()
  expect((await detail(page, id)).policy.mode).toBe('mirror')
  await mode.getByRole('button', { name: zhT('Change', {}, 'mode') }).click()
  await modeDialog
    .getByRole('radio', { name: new RegExp(zhT('Vault (default)').replace(/[()（）]/g, '.')) })
    .check()
  await modeDialog.getByRole('button', { name: zhT('Switch to vault mode') }).click()
  await expect(mode.getByText(zhT('Vault', {}, 'mode'), { exact: true })).toBeVisible()
  expect((await detail(page, id)).policy.mode).toBe('vault')

  // Versions, filters and the name, on the same tab.
  // Filters: only two albums.
  await region(page, zhT('Filters'))
    .getByRole('button', { name: zhT('Change', {}, 'filters') })
    .click()
  const filters = page.getByRole('dialog', { name: zhT('What to download') })
  await filters.getByLabel(zhT('Only these albums')).fill('Trips, Family')
  await filters.getByRole('button', { name: zhT('Save') }).click()
  await expect(page.getByText(zhT('Albums: {names}', { names: 'Trips, Family' }))).toBeVisible()
  expect((await detail(page, id)).filters.albums).toEqual(['Trips', 'Family'])

  const raw = page.getByRole('switch', {
    name: new RegExp(zhT('RAW + JPEG pairs').replace('+', '\\+')),
  })
  await expect(raw).toBeChecked()
  await raw.click()
  await expect(raw).not.toBeChecked()
  await page.reload()
  await expect(raw).not.toBeChecked()
  expect((await detail(page, id)).versions.rawPairs).toBe(false)
  await page.getByRole('textbox', { name: zhT('Name') }).fill('Family photos')
  await page
    .getByRole('button', { name: zhT('Save') })
    .first()
    .click()
  await expect(page.getByRole('heading', { level: 1, name: 'Family photos' })).toBeVisible()
  expect((await detail(page, id)).name).toBe('Family photos')
  await scan(page)
})

test('the file layout preview shows where files would go, and refuses a layout it cannot use', async ({
  page,
  server,
}) => {
  await setUpServer(page, server)
  const folder = join(server.backups, hua.folder)
  const preview = await callApi<{ template: string; examples: string[] }>(
    page,
    'POST',
    '/accounts/layout-preview',
    { template: '{yyyy}/{mm}/{filename}', accountFolder: folder },
  )
  expect(preview.status).toBe(200)
  expect(preview.body.examples.length).toBeGreaterThan(0)
  for (const example of preview.body.examples) {
    expect(example).toMatch(
      new RegExp(`^${folder.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}/photos/\\d{4}/\\d{2}/`),
    )
  }
  const refused = await callApi<{ code: string; fields: Record<string, { code: string }> }>(
    page,
    'POST',
    '/accounts/layout-preview',
    { template: '{nonsense}' },
  )
  expect(refused.status).toBe(422)
  expect(refused.body.fields.template?.code).toBe('template.invalid')
})

test('who can see it: a viewer added and removed, and a new owner', async ({ page, server }) => {
  await setUpServer(page, server)
  await createUserViaApi(page, huaUser)
  await createUserViaApi(page, meilingUser)
  const id = await accountId(page, hua.name)
  await page.goto(`/settings/accounts/${id}/access`)

  // A viewer, from the candidates.
  const who = page.getByRole('main')
  await who.getByRole('button', { name: zhT('Add viewer') }).click()
  const add = page.getByRole('dialog', { name: zhT('Add a viewer') })
  // The people to choose from (the segmented choice below is what they see).
  await expect(add.getByRole('group', { name: zhT('Who') }).getByRole('radio')).toHaveCount(2)
  await add.getByRole('radio', { name: meilingUser.displayName }).check()
  await scan(page)
  await add.getByRole('button', { name: zhT('Give access') }).click()
  await expect(who.getByText(meilingUser.displayName)).toBeVisible()
  expect((await detail(page, id)).viewers.map((v) => v.displayName)).toEqual([
    meilingUser.displayName,
  ])

  // Taken away again, on the tab of who can see it.
  await page.getByRole('tab', { name: zhT('Who can see it') }).click()
  await page
    .getByRole('button', { name: zhT('Remove {name}', { name: meilingUser.displayName }) })
    .click()
  await page
    .getByRole('alertdialog', {
      name: zhT("Remove {name}'s access?", { name: meilingUser.displayName }),
    })
    .getByRole('button', { name: zhT('Remove access') })
    .click()
  await expect(page.getByText(zhT('No viewers yet.'))).toBeVisible()
  expect((await detail(page, id)).viewers).toEqual([])

  // A new owner (an administrator's change); the owner before stays a viewer.
  const owner = await callApi(page, 'PUT', `/accounts/${id}/owner`, {
    userId: await userId(page, huaUser.username),
  })
  expect(owner.status).toBe(200)
  await page.reload()
  await expect(page.getByText(huaUser.displayName).first()).toBeVisible()
  const after = await detail(page, id)
  expect(after.owner?.displayName).toBe(huaUser.displayName)
  expect(after.viewers.map((v) => v.displayName)).toEqual([admin.displayName])
  // Someone who is not a user cannot own it.
  const nobody = await callApi<{ code: string; fields: Record<string, { code: string }> }>(
    page,
    'PUT',
    `/accounts/${id}/owner`,
    { userId: '999' },
  )
  expect(nobody.status).toBe(422)
  expect(nobody.body.fields.userId?.code).toBe('owner.required')

  // The audit log tells it (who the owner before was is checked on its own, below).
  await page.goto('/settings/audit')
  const ownerChange = serverText(
    '{actor} made {target} the owner of an iCloud account; {previous}, the owner before, can still see it as a viewer.',
    { actor: admin.displayName, target: huaUser.displayName, previous: '\u0000' },
  )
  const [head = '', tail = ''] = ownerChange.split('\u0000')
  await expect(
    page.getByText(new RegExp(`^${escapeRegExp(head)}.+${escapeRegExp(tail)}$`)).first(),
  ).toBeVisible()
  await expect(
    page
      .getByText(
        serverText('{actor} gave {target} access to an iCloud account.', {
          actor: admin.displayName,
          target: meilingUser.displayName,
        }),
      )
      .first(),
  ).toBeVisible()
})

test('the audit log names the owner before an owner change as everyone else is named', async ({
  page,
  server,
}) => {
  await setUpServer(page, server)
  await createUserViaApi(page, huaUser)
  const id = await accountId(page, hua.name)
  const owner = await callApi(page, 'PUT', `/accounts/${id}/owner`, {
    userId: await userId(page, huaUser.username),
  })
  expect(owner.status).toBe(200)
  await page.goto('/settings/audit')
  await expect(
    page
      .getByText(
        serverText(
          '{actor} made {target} the owner of an iCloud account; {previous}, the owner before, can still see it as a viewer.',
          { actor: admin.displayName, target: huaUser.displayName, previous: admin.displayName },
        ),
      )
      .first(),
  ).toBeVisible({ timeout: 5_000 })
})

test('the owner manages their account, a viewer only looks, anyone else finds nothing', async ({
  page,
  server,
  api,
}) => {
  api.expect(/^404 GET \/api\/v1\/accounts\/\d+ not_found/)
  await setUpServer(page, server)
  await createUserViaApi(page, huaUser)
  await createUserViaApi(page, meilingUser)
  await createUserViaApi(page, qiangUser)
  const id = await accountId(page, hua.name)
  expect(
    (await callApi(page, 'PUT', `/accounts/${id}/owner`, { userId: await userId(page, 'hua') }))
      .status,
  ).toBe(200)
  expect(
    (await callApi(page, 'PUT', `/accounts/${id}/viewers/${await userId(page, 'meiling')}`)).status,
  ).toBe(200)
  await signOutViaApi(page)

  // The owner: managing it, but not turning it off or removing it.
  await signIn(page, huaUser.username, huaUser.password)
  await page.goto(`/settings/accounts/${id}/sign-in`)
  await expect(page.getByRole('heading', { level: 1, name: hua.name })).toBeVisible()
  await expect(
    region(page, zhT('Schedule')).getByRole('button', { name: zhT('Change', {}, 'schedule') }),
  ).toBeVisible()
  await expect(
    page.getByText(zhT('Only an administrator can turn this account off or remove it.')),
  ).toBeVisible()
  expect((await callApi(page, 'PATCH', `/accounts/${id}`, { enabled: false })).status).toBe(403)
  expect((await callApi(page, 'DELETE', `/accounts/${id}`)).status).toBe(403)
  await scan(page)
  await signOutViaApi(page)

  // A viewer: read only, and the API refuses changes.
  await signIn(page, meilingUser.username, meilingUser.password)
  await page.goto(`/settings/accounts/${id}/sign-in`)
  await expect(page.getByRole('heading', { level: 1, name: hua.name })).toBeVisible()
  await expect(page.getByRole('button', { name: zhT('Change', {}, 'schedule') })).toHaveCount(0)
  expect((await callApi(page, 'PATCH', `/accounts/${id}`, { name: 'Mine' })).status).toBe(403)
  await scan(page)
  await signOutViaApi(page)

  // Someone else: not found, in the page and the API.
  await signIn(page, qiangUser.username, qiangUser.password)
  await page.goto(`/settings/accounts/${id}`)
  await expect(
    page.getByRole('heading', { level: 1, name: zhT('This iCloud account was not found') }),
  ).toBeVisible()
  expect((await callApi(page, 'GET', `/accounts/${id}`)).status).toBe(404)
})

test('removing an account keeps its files; erasing deletes only what the service wrote', async ({
  page,
  server,
  api,
}) => {
  api.expect(/^404 GET \/api\/v1\/accounts\/\d+ not_found/)
  await setUpServer(page, server)
  const huaFolder = join(server.backups, hua.folder)
  const mingFolder = join(server.backups, ming.folder)
  // Files someone put there themselves.
  writeFileSync(join(huaFolder, 'notes.txt'), 'kept by hand')
  writeFileSync(join(mingFolder, 'notes.txt'), 'kept by hand')

  // From the page: the files stay.
  const id = await accountId(page, hua.name)
  await page.goto(`/settings/accounts/${id}/sign-in`)
  await page.getByRole('button', { name: zhT('Remove…') }).click()
  const dialog = page.getByRole('dialog', { name: zhT('Remove {name}?', { name: hua.name }) })
  await expect(dialog).toContainText(huaFolder)
  await scan(page)
  await dialog
    .getByLabel(zhT('Type the name, {name}, to confirm', { name: hua.name }))
    .fill(hua.name)
  await dialog.getByRole('button', { name: zhT('Remove iCloud account') }).click()
  await expect(page).toHaveURL(/\/settings\/accounts$/)
  await expect(page.getByText(hua.appleId)).toHaveCount(0)
  expect(readFileSync(join(huaFolder, 'notes.txt'), 'utf8')).toBe('kept by hand')

  // Through the API: what removing would do, then an erase, confirmed by name.
  const other = await accountId(page, ming.name)
  const preview = await callApi<{
    name: string
    accountFolder: string | null
    backupFolder: string
    files: number
  }>(page, 'GET', `/accounts/${other}/removal`)
  expect(preview.body).toMatchObject({
    name: ming.name,
    accountFolder: mingFolder,
    backupFolder: join(mingFolder, 'photos'),
    files: 0,
  })
  const unconfirmed = await callApi<{ fields: Record<string, { code: string }> }>(
    page,
    'DELETE',
    `/accounts/${other}`,
    { files: 'erase', confirmName: 'not the name' },
  )
  expect(unconfirmed.status).toBe(422)
  expect(unconfirmed.body.fields.confirmName?.code).toBe('account.remove_confirmation')
  const erased = await callApi(page, 'DELETE', `/accounts/${other}`, {
    files: 'erase',
    confirmName: ming.name,
  })
  expect(erased.status).toBe(200)
  expect(erased.body).toEqual({ filesErased: 0, filesKept: 0 })
  expect(existsSync(join(mingFolder, 'notes.txt'))).toBe(true)
  await page.goto(`/settings/accounts/${other}`)
  await expect(
    page.getByRole('heading', { level: 1, name: zhT('This iCloud account was not found') }),
  ).toBeVisible()
})
