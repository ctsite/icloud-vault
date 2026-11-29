import { expect, type Page } from '@playwright/test'

import { enT, open, scan, test, zhT, type Translate } from './fixtures'
import { listItems, viewerUrl } from './viewer-flows'

/**
 * People in photos, from iCloud: the search suggests them (with their
 * faces) and filters by the one chosen, finds their photos by a part of a
 * Chinese name, and the viewer's info names them, says where the names come
 * from, and draws their faces on the photo on demand, labelled with their
 * names. The mock's people and faces come from its own API.
 */

interface Person {
  id: string
  accountId: string
  name: string
  count: number
  avatar: string | null
}

interface PhotoPerson {
  id: string
  name: string
  box: { x: number; y: number; width: number; height: number } | null
}

async function get<T>(page: Page, path: string): Promise<T> {
  return page.evaluate<T, string>(async (path) => {
    const response = await fetch(`/api/v1${path}`)
    if (!response.ok) throw new Error(`${path}: ${String(response.status)}`)
    return (await response.json()) as T
  }, path)
}

function escape(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
}

const cjk = /[\u3400-\u9fff]/

/** A photo showing someone, with a box for each of its named people. */
async function photoWithFaces(page: Page): Promise<{ id: string; people: PhotoPerson[] }> {
  const { people } = await get<{ people: Person[] }>(page, '/people')
  for (const person of people) {
    for (const item of await listItems(page, `person=${encodeURIComponent(person.id)}`, 10)) {
      const detail = await get<{ people: PhotoPerson[] }>(
        page,
        `/assets/${encodeURIComponent(item.id)}`,
      )
      if (detail.people.length > 0 && detail.people.every((p) => p.box)) {
        return { id: item.id, people: detail.people }
      }
    }
  }
  throw new Error('no photo with faces')
}

function flows(tr: Translate, zh: boolean) {
  test('the search suggests people and filters by the one chosen', async ({ page }) => {
    await open(page, '/search', 'user')
    await page.waitForLoadState('networkidle')
    const { people } = await get<{ people: Person[] }>(page, '/people')
    const person = people.find((p) => !cjk.test(p.name)) ?? people[0]
    if (!person) throw new Error('nobody named')
    const typed = person.name.slice(0, 3)
    await page.getByRole('combobox', { name: tr('Search photos') }).fill(typed)
    const group = page
      .getByRole('listbox', { name: tr('Search suggestions') })
      .getByRole('group', { name: tr('People') })
    const option = group.getByRole('option', { name: new RegExp(`^${escape(person.name)}`) })
    await expect(option).toBeVisible()
    // Their face from iCloud.
    await expect(option.locator('img')).toHaveAttribute('src', person.avatar ?? '')
    await scan(page)
    await option.click()
    await expect.poll(() => new URL(page.url()).searchParams.get('person')).toBe(person.id)
    await expect(
      page.getByRole('button', {
        name: tr('Remove filter: {filter}', {
          filter: tr('Person: {name}', { name: person.name }),
        }),
      }),
    ).toBeVisible()
    // The results: the photos showing them, as many as suggested.
    const total = (
      await get<{ total: number }>(
        page,
        `/library/buckets?granularity=none&person=${encodeURIComponent(person.id)}`,
      )
    ).total
    expect(total).toBe(person.count)
    await expect(
      page
        .getByRole('region', { name: tr('Search results') })
        .locator('a[href^="/photo/"]')
        .first(),
    ).toBeVisible()
  })

  test('a part of a Chinese name finds the photos showing them', async ({ page }) => {
    await open(page, '/search', 'super-admin')
    await page.waitForLoadState('networkidle')
    const { people } = await get<{ people: Person[] }>(page, '/people')
    const person = people.find((p) => cjk.test(p.name) && p.name.length >= 3)
    if (!person) throw new Error('nobody with a Chinese name')
    // The given name, without the family name.
    const part = person.name.slice(1)
    const found = await listItems(page, `q=${encodeURIComponent(part)}`, 500)
    const theirs = await listItems(page, `person=${encodeURIComponent(person.id)}`, 500)
    expect(theirs.length).toBeGreaterThan(0)
    expect(found.map((f) => f.id)).toEqual(expect.arrayContaining(theirs.map((t) => t.id)))
    await page.goto(`/search?q=${encodeURIComponent(part)}`)
    await expect(
      page
        .getByRole('region', { name: tr('Search results') })
        .locator('a[href^="/photo/"]')
        .first(),
    ).toBeVisible()
    if (zh) {
      await page.getByRole('combobox', { name: tr('Search photos') }).fill(part)
      await expect(
        page
          .getByRole('listbox', { name: tr('Search suggestions') })
          .getByRole('group', { name: tr('People') })
          .getByRole('option', { name: new RegExp(`^${escape(person.name)}`) })
          .first(),
      ).toBeVisible()
    }
  })

  test('the viewer names the people from iCloud and draws their faces on demand', async ({
    page,
  }) => {
    await open(page, '/', 'user')
    await page.waitForLoadState('networkidle')
    const photo = await photoWithFaces(page)
    await page.goto(viewerUrl(photo.id))
    await expect(page.getByTestId('viewer-photo')).toBeVisible()
    const info = page.getByRole('complementary', { name: tr('Info') })
    await expect(info).toBeVisible()
    const people = info.getByTestId('viewer-people')
    const names = [...new Set(photo.people.map((p) => p.name))]
    for (const name of names) {
      await expect(people.getByRole('link', { name, exact: true })).toHaveAttribute(
        'href',
        /\/search\?person=/,
      )
    }
    // Where the names come from, and that the website does not recognise faces.
    await expect(info.getByText(tr('From iCloud'))).toBeVisible()
    await expect(
      info.getByText(
        tr(
          'Named on your Apple devices and kept in iCloud. This website does not recognise faces itself.',
        ),
      ),
    ).toBeVisible()
    // The faces, drawn on the photo with the names.
    await expect(page.getByTestId('viewer-box')).toHaveCount(0)
    await info.getByRole('switch', { name: tr('Show their faces on the photo') }).click()
    const boxes = page.getByTestId('viewer-box')
    await expect(boxes).toHaveCount(photo.people.length)
    for (const name of names)
      await expect(boxes.getByText(name, { exact: true }).first()).toBeVisible()
    // Each box sits where iCloud says, on the photo as shown.
    const shown = await page.getByTestId('viewer-photo').boundingBox()
    const first = await boxes.first().boundingBox()
    const expected = photo.people[0]?.box
    if (!shown || !first || !expected) throw new Error('no box')
    expect(Math.abs(first.x - (shown.x + expected.x * shown.width))).toBeLessThan(4)
    expect(Math.abs(first.width - expected.width * shown.width)).toBeLessThan(4)
    await scan(page)
    // A name opens the photos showing them.
    await people.getByRole('link', { name: names[0] ?? '', exact: true }).click()
    await expect(page).toHaveURL(/\/search\?person=/)
  })
}

test('the albums list the people named in iCloud, each opening their photos', async ({ page }) => {
  await open(page, '/albums', 'user')
  await page.waitForLoadState('networkidle')
  const { people } = await get<{ people: Person[] }>(page, '/people')
  const section = page.getByRole('region', { name: zhT('People') })
  await expect(section.getByRole('link')).toHaveCount(people.length)
  const first = people[0]
  if (!first) throw new Error('nobody named')
  const card = section.getByRole('link', { name: new RegExp(`^${escape(first.name)}`) })
  await expect(card.locator('img')).toHaveAttribute('src', first.avatar ?? '')
  await expect(card).toContainText(zhT('{n} items', { count: first.count, n: first.count }))
  await scan(page)
  await card.click()
  await expect.poll(() => new URL(page.url()).searchParams.get('person')).toBe(first.id)
})

test.describe('in Traditional Chinese', () => flows(zhT, true))
test.describe('in English', () => {
  test.use({ locale: 'en-US' })
  flows(enT, false)
})
