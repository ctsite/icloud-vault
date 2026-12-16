/**
 * Files against the real server and the test kit's stand-in for iCloud
 * Drive (`--drive`, docs/testing-stand-in.md, "The sample drive"): the
 * backup turned on in four steps, the first sync bringing the drive in,
 * browsing, previews, downloads and archives, removing, restoring and
 * clearing, search, and who sees the files.
 */
import { join } from 'node:path'

import type { Page } from '@playwright/test'

import {
  admin,
  callApi,
  createUserViaApi,
  expect,
  linkAccount,
  scan,
  setUpServer,
  signOutViaApi,
  test,
  zhT,
  type LinkedAccount,
} from './fixtures'
import type { RunningServer } from './server'
import { samplePdf } from '../src/mocks/files/pdf'
import type { ICloudStandIn } from './standins/icloud'

test.use({
  icloudOptions: { items: 6, drive: true },
  serverOptions: async ({ icloud }, provide) => {
    await provide({ env: icloud.env })
  },
})

interface Drive {
  accountId: string
  state: string
  rootId: string | null
  fileCount: number
}

async function linked(page: Page, server: RunningServer, icloud: ICloudStandIn) {
  await setUpServer(page, server)
  return linkAccount(page, server, icloud, { name: "Ming's iCloud", folder: 'ming' })
}

/** Waits until the drive's first sync has brought every file of the sample. */
async function driveReady(page: Page, accountId: string): Promise<Drive> {
  let found: Drive | undefined
  await expect
    .poll(
      async () => {
        const answer = await callApi<{ drives: Drive[] }>(page, 'GET', '/files/locations')
        found = answer.body.drives.find((d) => d.accountId === accountId)
        return found ? `${found.state} ${found.fileCount}` : 'none'
      },
      { timeout: 90_000, intervals: [500, 1_000, 2_000] },
    )
    .toMatch(/^ok (1[0-9]|[2-9][0-9])$/)
  if (!found) throw new Error('no drive')
  return found
}

/** Turns the backup on through the API and waits for the first sync. */
async function backedUp(page: Page, _server: RunningServer, account: LinkedAccount) {
  const turned = await callApi(page, 'PUT', `/accounts/${account.id}/files`, {
    // No folder: the account folder's files/ is the only one.
    enabled: true,
    startSync: true,
  })
  expect(turned.status, JSON.stringify(turned.body)).toBe(200)
  return driveReady(page, account.id)
}

async function signIn(page: Page, username: string, password: string) {
  await page.goto('/login')
  await page.getByLabel(zhT('User name')).fill(username)
  await page.getByLabel(zhT('Password'), { exact: true }).fill(password)
  await page.getByRole('button', { name: zhT('Sign in'), exact: true }).click()
  await expect(page).not.toHaveURL(/\/login/)
}

test('turns the backup on in three steps, and the first sync brings the drive in', async ({
  page,
  server,
  icloud,
}) => {
  const account = await linked(page, server, icloud)
  await page.goto(`/settings/accounts/${account.id}/files`)
  await page.getByRole('button', { name: zhT('Turn on the backup of files') }).click()
  const flow = page.getByRole('region', { name: zhT('Turn on the backup of files') })
  // The account folder's files/: nothing to choose, so no step for it.
  await expect(flow).toContainText(join(account.folder, 'files'))
  await expect(flow.getByLabel(zhT('Files folder'))).toHaveCount(0)
  await flow.getByRole('button', { name: zhT('Next', {}, 'step') }).click()
  // The top level as iCloud has it now: the user's folders and the apps' own.
  for (const name of ['Documents', 'Empty', 'Pages', 'Numbers']) {
    await expect(flow.getByRole('checkbox', { name })).toBeChecked()
  }
  await scan(page)
  await flow.getByRole('button', { name: zhT('Next', {}, 'step') }).click()
  await expect(flow).toContainText(zhT('Every top-level folder'))
  await flow.getByRole('button', { name: zhT('Start the first sync') }).click()
  await expect(
    page.getByText(zhT('The backup of files is on; the first sync started.'), { exact: true }),
  ).toBeVisible()
  await driveReady(page, account.id)

  // Files opens the drive.
  await page.goto('/files')
  await expect(page).toHaveURL(new RegExp(`/files/drives/${account.id}$`))
  const top = page.getByRole('table', { name: zhT('{name} Drive', { name: "Ming's iCloud" }) })
  for (const name of ['Documents', 'Empty', 'Pages', 'Numbers', 'Archive.zip', 'README']) {
    await expect(top.getByRole('link', { name, exact: true })).toBeVisible()
  }
  await scan(page)
  await top.getByRole('link', { name: 'Documents', exact: true }).click()
  const documents = page.getByRole('table', { name: 'Documents' })
  for (const name of ['Trips', 'Report.pdf', 'Notes.txt', 'Empty.txt']) {
    await expect(documents.getByRole('link', { name, exact: true })).toBeVisible()
  }
  // The info of a file: where it is on the NAS, its checksum, where it is stored.
  await documents.getByRole('row', { name: /Notes\.txt/ }).click()
  const info = page.getByRole('complementary', { name: zhT('Info') })
  await expect(info.getByTestId('file-stored')).toHaveText(zhT('In the vault and iCloud'))
  await expect(info).toContainText(join(server.backups, 'ming', 'files', 'Documents', 'Notes.txt'))
  // The empty folder says where its content comes from.
  await page.goto(`/files/drives/${account.id}`)
  await top.getByRole('link', { name: 'Empty', exact: true }).click()
  await expect(page.getByRole('heading', { name: zhT('This folder is empty') })).toBeVisible()
})

test('previews text, images and PDFs from the server, and downloads', async ({
  page,
  server,
  icloud,
}) => {
  const account = await linked(page, server, icloud)
  await backedUp(page, server, account)
  await page.goto(`/files/drives/${account.id}`)
  await page.getByRole('link', { name: 'Documents', exact: true }).click()
  await page.getByRole('link', { name: 'Notes.txt', exact: true }).click()
  await expect(page.getByTestId('file-text')).toContainText('Things to pack')
  await scan(page)
  // The file itself, as an attachment.
  const download = page.waitForEvent('download')
  await page
    .getByRole('button', { name: zhT('Download') })
    .first()
    .click()
  expect((await download).suggestedFilename()).toBe('Notes.txt')
  // The folder's other files, one after another.
  await page.keyboard.press('ArrowLeft')
  await expect(
    page.getByTestId('file-preview').getByRole('heading', { level: 1, name: 'Empty.txt' }),
  ).toBeVisible()
  await page.keyboard.press('Escape')
  // The stand-in's PDF is a header and noise: it can't be drawn, so the preview says so and offers the file.
  await page.getByRole('link', { name: 'Report.pdf', exact: true }).click()
  const preview = page.getByTestId('file-preview')
  await expect(preview).toContainText(
    zhT("This file couldn't be shown here. Download it to open it."),
  )
  await expect(preview.getByRole('button', { name: zhT('Download') }).last()).toBeEnabled()
  await page.goto(`/files/drives/${account.id}`)
  await page.getByRole('link', { name: 'Documents', exact: true }).click()
  await page.getByRole('link', { name: 'Trips', exact: true }).click()
  await page.getByRole('link', { name: 'Lisbon 2024', exact: true }).click()
  // The composed and decomposed forms of one name are two files.
  await expect(
    page.getByRole('table', { name: 'Lisbon 2024' }).getByTestId('file-row'),
  ).toHaveCount(3)
  // The image is asked from `view` as a JPEG. The stand-in's pictures are a JPEG header and
  // noise that no browser draws, so the preview falls back to the file and its download.
  const view = page.waitForResponse((r) => /\/files\/items\/[^/]+\/view/.test(r.url()))
  await page.getByRole('link', { name: 'Café.jpg' }).click()
  const answer = await view
  expect(answer.status()).toBe(200)
  expect(answer.headers()['content-type']).toBe('image/jpeg')
  expect(answer.headers()['x-content-type-options']).toBe('nosniff')
  await expect(page.getByTestId('file-preview')).toContainText(
    zhT("This file couldn't be shown here. Download it to open it."),
  )
})

test('draws a real PDF and picture from the server’s answers, under its headers and policy', async ({
  page,
  server,
  icloud,
}) => {
  const account = await linked(page, server, icloud)
  await backedUp(page, server, account)
  // The stand-in's bytes are noise: keep the server's answer (status and headers), give it a real body.
  const picture = await page.screenshot({ clip: { x: 0, y: 0, width: 64, height: 48 } })
  const real = async (route: import('@playwright/test').Route, body: Buffer) => {
    const response = await route.fetch()
    expect(response.headers()['x-content-type-options']).toBe('nosniff')
    await route.fulfill({ response, body })
  }
  await page.route(/\/files\/items\/[^/]+\/view/, async (route) => {
    const url = route.request().url()
    const detail = await callApi<{ name: string }>(
      page,
      'GET',
      new URL(url).pathname.replace('/api/v1', '').replace(/\/view$/, ''),
    )
    if (detail.body.name.endsWith('.pdf')) {
      await real(route, Buffer.from(samplePdf('Report', 3)))
    } else {
      await real(route, picture)
    }
  })
  await page.goto(`/files/drives/${account.id}`)
  await page.getByRole('link', { name: 'Documents', exact: true }).click()
  await page.getByRole('link', { name: 'Report.pdf', exact: true }).click()
  // PDF.js and its worker come from the server's own website, under its policy.
  await expect(page.getByTestId('pdf-page')).toHaveCount(3)
  await expect(page.getByRole('toolbar', { name: zhT('Pages') })).toContainText(
    zhT('Page {n} of {total}', { n: 1, total: 3 }),
  )
  await scan(page)
  await page.goto(`/files/drives/${account.id}`)
  await page.getByRole('link', { name: 'Documents', exact: true }).click()
  await page.getByRole('link', { name: 'Trips', exact: true }).click()
  await page.getByRole('link', { name: 'Lisbon 2024', exact: true }).click()
  await page.getByRole('link', { name: 'Café.jpg' }).click()
  const image = page.getByRole('img', { name: 'Café.jpg' })
  await expect(image).toBeVisible()
  await expect.poll(() => image.evaluate((img: HTMLImageElement) => img.naturalWidth)).toBe(64)
})

test('the overview, the vault and the account count the files apart', async ({
  page,
  server,
  icloud,
}) => {
  const account = await linked(page, server, icloud)
  const drive = await backedUp(page, server, account)
  await page.goto('/settings/overview')
  await expect(page.getByRole('link', { name: new RegExp("Ming's iCloud") }).first()).toContainText(
    zhT('Files'),
  )
  // The disk of the backup root counts the photos and the files apart, and each account's.
  const escaped = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  const disk = page.getByRole('group', { name: new RegExp(escaped(server.backups)) })
  await expect(
    disk.getByRole('listitem').filter({ hasText: zhT('Files (iCloud Drive)') }),
  ).toBeVisible()
  await disk.getByRole('button', { name: new RegExp(zhT('Usage by account')) }).click()
  const filesPart = new RegExp(
    escaped(zhT('Files {size}', { size: 'SIZE' }))
      .replace('SIZE', '.+')
      .replace(/ /g, '[\\s\u00a0]'),
  )
  await expect(disk.getByRole('link', { name: "Ming's iCloud", exact: true })).toBeVisible()
  await expect(disk.getByText(filesPart)).toBeVisible()
  await page.goto('/settings/vault')
  await expect(page.getByText(zhT('Files only in the vault'))).toBeVisible()
  // The space of the account's disk, without the disk's size.
  const space = page.getByRole('region', { name: zhT('Space'), exact: true })
  await expect(space).toContainText("Ming's iCloud")
  await expect(space.getByText(filesPart)).toBeVisible()
  await expect(space).not.toContainText(zhT('Other data'))
  await page.goto(`/settings/accounts/${account.id}`)
  const figures = page.getByRole('region', {
    name: zhT('{account} in figures', { account: "Ming's iCloud" }),
  })
  await expect(figures).toContainText(String(drive.fileCount))
})

test('archives a folder, removes, restores and clears', async ({ page, server, icloud }) => {
  const account = await linked(page, server, icloud)
  await backedUp(page, server, account)
  await page.goto(`/files/drives/${account.id}`)
  await page.getByRole('link', { name: 'Documents', exact: true }).click()
  // A folder as one ZIP, keeping its folders.
  await page.getByRole('button', { name: zhT('Actions for {name}', { name: 'Trips' }) }).click()
  const archive = page.waitForEvent('download')
  await page.getByRole('menuitem', { name: zhT('Download as a ZIP') }).click()
  expect((await archive).suggestedFilename()).toBe('Trips.zip')

  // Remove two items: they go to the files' trash, nothing changes in iCloud.
  await page.getByRole('button', { name: zhT('Select'), exact: true }).click()
  await page.getByRole('checkbox', { name: zhT('Choose {name}', { name: 'Trips' }) }).check()
  await page.getByRole('checkbox', { name: zhT('Choose {name}', { name: 'Notes.txt' }) }).check()
  await page
    .getByRole('toolbar', { name: zhT('Selection') })
    .getByRole('button', { name: zhT('Remove from the vault') })
    .click()
  const dialog = page.getByRole('alertdialog')
  await expect(dialog).toContainText(
    zhT(
      'The {n} items go to the trash first, with the {nested} items inside the folders, and can be restored for {days} days; only then are they deleted from the NAS.',
      { n: 2, nested: 5, days: 30 },
    ),
  )
  await dialog.getByRole('button', { name: zhT('Move to the trash') }).click()
  await expect(page.getByRole('link', { name: 'Trips', exact: true })).toHaveCount(0)

  await page.goto('/files/trash')
  const trash = page.getByRole('table', { name: zhT('Trash') })
  await expect(trash.getByTestId('file-row')).toHaveCount(2)
  await expect(trash.getByRole('row', { name: /Trips/ })).toContainText(
    zhT('{n} days left', { n: 30 }),
  )
  await scan(page)
  await trash.getByRole('checkbox', { name: zhT('Choose {name}', { name: 'Trips' }) }).check()
  await page
    .getByRole('toolbar', { name: zhT('Selection') })
    .getByRole('button', { name: zhT('Restore') })
    .click()
  await expect(trash.getByTestId('file-row')).toHaveCount(1)
  await page.getByRole('button', { name: zhT('Empty the trash') }).click()
  await page
    .getByRole('alertdialog')
    .getByRole('button', { name: zhT('Empty the trash') })
    .click()
  await expect(page.getByRole('heading', { name: zhT('The trash is empty') })).toBeVisible()

  // Trips came back whole; Notes.txt is gone from the NAS.
  await page.goto(`/files/drives/${account.id}`)
  await page.getByRole('link', { name: 'Documents', exact: true }).click()
  await expect(page.getByRole('link', { name: 'Trips', exact: true })).toBeVisible()
  await expect(page.getByRole('link', { name: 'Notes.txt', exact: true })).toHaveCount(0)
  // Audited per account and action.
  const audit = await callApi<{ items: { action: string }[] }>(page, 'GET', '/audit?limit=200')
  expect(audit.body.items.map((e) => e.action).filter((a) => a.startsWith('files.'))).toEqual(
    expect.arrayContaining(['files.enable', 'files.trash', 'files.restore', 'files.purge']),
  )
})

test('search finds files by name and by the folders they are in', async ({
  page,
  server,
  icloud,
}) => {
  const account = await linked(page, server, icloud)
  await backedUp(page, server, account)
  await page.goto('/search?q=lisbon')
  const files = page.getByRole('list', { name: zhT('Files and folders') })
  await expect(files.getByRole('link', { name: /^Lisbon 2024 / })).toBeVisible()
  await expect(files.getByRole('link', { name: /^Clip\.mov / })).toBeVisible()
  await scan(page)
  // The suggestions offer files too; a folder opens in Files.
  const box = page.getByRole('combobox', { name: zhT('Search photos') })
  await expect(box).toHaveValue('lisbon')
  await box.fill('itinerary')
  await page.getByRole('option', { name: /Itinerary\.csv/ }).click()
  await expect(page.getByTestId('file-preview')).toContainText('Itinerary.csv')
})

test('a viewer sees the photos only until given the files too', async ({
  page,
  server,
  icloud,
}) => {
  const account = await linked(page, server, icloud)
  const drive = await backedUp(page, server, account)
  const hua = {
    username: 'hua',
    displayName: 'Hua Wang',
    role: 'user' as const,
    password: 'another long sentence of words',
  }
  await createUserViaApi(page, hua)
  const users = await callApi<{ items: { id: string; username: string }[] }>(page, 'GET', '/users')
  const huaId = users.body.items.find((u) => u.username === 'hua')?.id ?? ''
  // A viewer of the photos (no body: photos only).
  expect((await callApi(page, 'PUT', `/accounts/${account.id}/viewers/${huaId}`)).status).toBe(200)

  await signOutViaApi(page)
  await signIn(page, hua.username, hua.password)
  // No account's files: no Files in the navigation, and the drive is not there.
  const nav = page.getByRole('navigation', { name: zhT('Main') })
  await expect(nav.getByRole('link', { name: zhT('Photos') })).toBeVisible()
  await expect(nav.getByRole('link', { name: zhT('Files') })).toHaveCount(0)
  const denied = await callApi(page, 'GET', `/files/folders/${drive.rootId ?? ''}`)
  expect(denied.status).toBe(404)

  // The owner gives the files too, from who can see the account.
  await signOutViaApi(page)
  await signIn(page, admin.username, admin.password)
  await page.goto(`/settings/accounts/${account.id}/access`)
  await page.getByRole('combobox', { name: zhT('What {name} sees', { name: 'Hua Wang' }) }).click()
  await page.getByRole('option', { name: zhT('Photos and files') }).click()
  await expect(
    page.getByText(zhT('{name} sees the photos and files now.', { name: 'Hua Wang' }), {
      exact: true,
    }),
  ).toBeVisible()

  await signOutViaApi(page)
  await signIn(page, hua.username, hua.password)
  await nav.getByRole('link', { name: zhT('Files') }).click()
  await expect(page).toHaveURL(new RegExp(`/files/drives/${account.id}$`))
  await page.getByRole('link', { name: 'Documents', exact: true }).click()
  await page.getByRole('button', { name: zhT('Select'), exact: true }).click()
  const bar = page.getByRole('toolbar', { name: zhT('Selection') })
  await expect(bar.getByRole('button', { name: zhT('Download ZIP') })).toBeVisible()
  // Only the owner removes.
  await expect(bar.getByRole('button', { name: zhT('Remove from the vault') })).toHaveCount(0)
})
