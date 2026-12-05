/**
 * Shared albums against the real server and the test kit's stand-in for
 * iCloud (`--shared-albums`, docs/testing-stand-in.md, "The sample shared
 * albums"): "Garden party", which the account shares (the older kind,
 * reduced copies, added by two people), and "Mountain trip", shared with
 * it. The first sync brings them in; the list, an album, its batches and
 * items, the search's part, the viewer, the account's settings, following
 * iCloud's deletions and removing an album from the vault.
 */
import type { Page } from '@playwright/test'

import {
  callApi,
  expect,
  linkAccount,
  setUpServer,
  test,
  zhT,
  type LinkedAccount,
} from './fixtures'
import type { RunningServer } from './server'
import type { ICloudStandIn } from './standins/icloud'

test.use({
  icloudOptions: { items: 6, sharedAlbums: true },
  serverOptions: async ({ icloud }, provide) => {
    await provide({ env: icloud.env })
  },
})

interface Card {
  id: string
  accountId: string
  copies: { id: string; accountId: string }[]
  name: string | null
  owned: boolean
  ownerName: string | null
  notSharedSince: string | null
  count: number
  videos: number
  reduced: boolean
}

interface Batch {
  addedBy: string | null
  byAccount: boolean
  addedAt: string | null
  count: number
  after: string
}

interface Detail extends Card {
  members: { name: string | null; owner: boolean; accepted: boolean; isAccount: boolean }[]
  folder: string | null
  batches: Batch[]
  error: unknown
  held: unknown
}

async function linked(page: Page, server: RunningServer, icloud: ICloudStandIn) {
  await setUpServer(page, server)
  return linkAccount(page, server, icloud, { name: "Ming's iCloud", folder: 'ming' })
}

/** The account's shared albums once the sync has brought both of the sample's. */
async function albums(page: Page): Promise<Card[]> {
  let items: Card[] = []
  await expect
    .poll(
      async () => {
        items = (await callApi<{ items: Card[] }>(page, 'GET', '/shared-albums')).body.items
        return items
          .filter((a) => a.count > 0)
          .map((a) => a.name)
          .sort()
      },
      { timeout: 60_000, intervals: [500, 1_000] },
    )
    .toEqual(['Garden party', 'Mountain trip'])
  return items
}

function byName(items: Card[], name: string): Card {
  const found = items.find((a) => a.name === name)
  if (!found) throw new Error(`no shared album ${name}`)
  return found
}

test('the first sync brings both shared albums, apart from the library', async ({
  page,
  server,
  icloud,
}) => {
  const account: LinkedAccount = await linked(page, server, icloud)
  const items = await albums(page)
  const garden = byName(items, 'Garden party')
  expect(garden).toMatchObject({ owned: true, reduced: true, count: 5, videos: 1 })
  expect(garden.copies).toEqual([{ id: garden.id, accountId: account.id }])
  const mountain = byName(items, 'Mountain trip')
  expect(mountain).toMatchObject({ owned: false, count: 3, notSharedSince: null })

  // An album: its people, what was added together, where its files are.
  const detail = (await callApi<Detail>(page, 'GET', `/shared-albums/${garden.id}`)).body
  expect(detail.folder).toBe('shared-albums/Garden party')
  expect(detail.members.some((m) => m.isAccount && m.owner)).toBe(true)
  expect(detail.batches.reduce((sum, b) => sum + b.count, 0)).toBe(5)
  expect(detail.batches.some((b) => b.byAccount)).toBe(true)
  expect(detail.batches.some((b) => !b.byAccount)).toBe(true)
  expect(detail.error).toBeNull()
  expect(detail.held).toBeNull()

  // Its items, newest addition first; a batch's `after` opens the page that begins with it.
  const page1 = await callApi<{ items: { id: string }[] }>(
    page,
    'GET',
    `/library/assets?sharedAlbum=${garden.id}&limit=50`,
  )
  expect(page1.body.items).toHaveLength(5)
  // A batch's `after` opens the page that begins with it. The server groups
  // by person and batch (or day), not by runs: here the account's and the
  // guest's photos alternate, so the page goes on with the other's items.
  for (const batch of detail.batches) {
    const from = await callApi<{ items: { id: string }[] }>(
      page,
      'GET',
      `/library/assets?sharedAlbum=${garden.id}&after=${encodeURIComponent(batch.after)}&limit=1`,
    )
    const head = await callApi<{
      sharedAlbum: { addedByAccount: boolean; addedAt: string | null }
    }>(page, 'GET', `/assets/${from.body.items[0]?.id ?? ''}`)
    expect(head.body.sharedAlbum).toMatchObject({
      addedByAccount: batch.byAccount,
      addedAt: batch.addedAt,
    })
  }
  const first = await callApi<{
    sharedAlbum: { id: string; total: number; reduced: boolean; path: string | null } | null
    files: { destination: string }[]
  }>(page, 'GET', `/assets/${page1.body.items[0]?.id ?? ''}`)
  expect(first.body.sharedAlbum).toMatchObject({ id: garden.id, total: 5, reduced: true })
  expect(first.body.sharedAlbum?.path).toMatch(/^shared-albums\/Garden party\//)

  // Not in the library's lists; the search's part lists both albums.
  const library = await callApi<{ total: number }>(page, 'GET', '/library/buckets?granularity=none')
  expect(library.body.total).toBe(icloud.items - icloud.hidden)
  const part = await callApi<{ total: number }>(
    page,
    'GET',
    '/library/buckets?granularity=none&sharedAlbums=true',
  )
  expect(part.body.total).toBe(8)
  const refused = await callApi<{ fields: Record<string, unknown> }>(
    page,
    'GET',
    `/library/assets?sharedAlbum=${garden.id}&sharedAlbums=true`,
  )
  expect(refused.status).toBe(422)
  expect(Object.keys(refused.body.fields)).toEqual(['sharedAlbums'])

  // The account's figures, as the list has its albums (the stand-in's empty
  // album of the newer kind counts too).
  const settings = await callApi<{
    sharedAlbums: {
      enabled: boolean
      follow: boolean
      albums: number
      owned: number
      subscribed: number
      items: number
    }
  }>(page, 'GET', `/accounts/${account.id}`)
  expect(settings.body.sharedAlbums).toMatchObject({
    enabled: true,
    follow: false,
    albums: items.length,
    owned: items.filter((a) => a.owned).length,
    subscribed: items.filter((a) => !a.owned).length,
    items: 8,
  })
})

test('the website shows them, opens them and removes one from the vault', async ({
  page,
  server,
  icloud,
}) => {
  const account = await linked(page, server, icloud)
  const items = await albums(page)
  const garden = byName(items, 'Garden party')
  const mountain = byName(items, 'Mountain trip')

  // The album list: a section of their own, one card each.
  await page.goto('/albums')
  const section = page.getByRole('region', { name: zhT('Shared albums'), exact: true })
  await expect(section.getByRole('link', { name: /^Garden party/ })).toContainText(
    zhT('Shared from this account'),
  )
  await expect(section.getByRole('link', { name: /^Mountain trip/ })).toHaveAttribute(
    'href',
    `/albums/shared-albums/${encodeURIComponent(mountain.id)}`,
  )

  // An album: its batches as the server groups them, each headed by who added it.
  await section.getByRole('link', { name: /^Garden party/ }).click()
  await expect(page.getByRole('heading', { level: 1, name: 'Garden party' })).toBeVisible()
  const detail = (await callApi<Detail>(page, 'GET', `/shared-albums/${garden.id}`)).body
  const groups = page.getByRole('main').getByRole('heading', { level: 2 })
  await expect(groups).toHaveCount(detail.batches.length)
  await expect(groups.filter({ hasText: "Ming's iCloud" }).first()).toBeVisible()
  // The stand-in's album keeps reduced copies, as iCloud's older kind does.
  await expect(
    page.getByText(
      zhT(
        'The files of this album are reduced copies: iCloud keeps shared albums in the smaller versions made when they were shared, photos at most 2048 pixels on the long edge and videos at most 720p. Its photos are not in the timeline or the library.',
      ),
    ),
  ).toBeVisible()

  // An item in the viewer: its album and its reduced copy.
  await page.locator('main a[href^="/photo/"]').first().click()
  const panel = page.getByRole('complementary', { name: zhT('A photo in a shared album') })
  await expect(panel.getByRole('link', { name: 'Garden party' })).toBeVisible()
  await expect(panel.getByText(zhT('Reduced copy')).first()).toBeVisible()

  // The account's settings: the switch on, the figures, following off.
  await page.goto(`/settings/accounts/${encodeURIComponent(account.id)}/photos`)
  await expect(page.getByRole('switch', { name: zhT('Sync shared albums') })).toBeChecked()
  const follow = page.getByRole('switch', { name: zhT('Follow deletions in iCloud') })
  await expect(follow).not.toBeChecked()
  await follow.click()
  await page
    .getByRole('alertdialog')
    .getByRole('button', { name: zhT('Follow deletions') })
    .click()
  await expect(follow).toBeChecked()
  const followed = await callApi<{ sharedAlbums: { follow: boolean; followSince: string | null } }>(
    page,
    'GET',
    `/accounts/${account.id}`,
  )
  expect(followed.body.sharedAlbums.follow).toBe(true)
  expect(followed.body.sharedAlbums.followSince).not.toBeNull()

  // Removing the album the account shares: its items go to the trash.
  await page.goto(`/albums/shared-albums/${encodeURIComponent(garden.id)}`)
  await expect(page.locator('main a[href^="/photo/"]').first()).toBeVisible()
  await page.getByRole('button', { name: zhT('Download the album') }).click()
  await page
    .getByRole('menuitem', { name: new RegExp(zhT('Remove the album from the vault')) })
    .click()
  await page
    .getByRole('alertdialog')
    .getByRole('button', { name: zhT('Move to the trash') })
    .click()
  await expect(
    page.getByText(zhT('{count} items moved to the trash', { count: 5 })).first(),
  ).toBeVisible()
  await expect(
    page.getByRole('heading', { name: zhT('None of its items are in the vault') }),
  ).toBeVisible()
  const trash = await callApi<{ total: number }>(
    page,
    'GET',
    `/library/buckets?granularity=none&area=trash&sharedAlbum=${garden.id}`,
  )
  expect(trash.body.total).toBe(5)
})
