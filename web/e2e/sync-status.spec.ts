import { avatarButton, expect, expectNoHorizontalScroll, open, test, zhT } from './fixtures'
import { openSyncStatus, syncButton, syncPanel, syncRow, textPattern } from './sync-flows'

const tr = zhT
const retryAfter = textPattern(tr, 'You can retry after {time}.', ['time'])

test.describe('the sync status in the top bar', () => {
  test('sums up the accounts on the button and lists them with what each needs', async ({
    page,
  }) => {
    await open(page, '/', 'super-admin')
    const button = syncButton(page, tr)
    // Hua's first sync runs; Meiling's iCloud needs signing in again. Dad's isn't Ming's to see.
    await expect(button).toHaveAccessibleName(
      tr('Sync status: {details}', {
        details: `${tr('{count} accounts syncing', { count: 1 })}、${tr('{count} need attention', { count: 1 })}`,
      }),
    )
    await expect(button.locator('svg[data-ring="progress"]')).toHaveCount(1)
    await expect(button).toHaveAttribute('data-sync-alert', 'true')

    const panel = await openSyncStatus(page, tr)
    await expect(panel.getByRole('listitem')).toHaveCount(4)
    await expect(
      panel.getByText(
        tr('{accounts}: {details}', {
          accounts: tr('{n} iCloud accounts', { n: 4 }),
          details: `${tr('{count} syncing', { count: 1 })}、${tr('{count} need attention', { count: 1 })}`,
        }),
      ),
    ).toBeVisible()
    await expect(
      syncRow(page, tr, "Ming's iCloud").getByRole('button', { name: tr('Sync now') }),
    ).toBeVisible()
    await expect(
      syncRow(page, tr, "Meiling's iCloud").getByRole('link', { name: tr('Sign in again') }),
    ).toHaveAttribute('href', '/accounts/a_meiling/verify')
    await expect(panel.getByRole('listitem').filter({ hasText: "Dad's iCloud" })).toHaveCount(0)
    // The disabled account has no button; the running one shows its photos' progress.
    await expect(syncRow(page, tr, "Ming's old iCloud").getByRole('button')).toHaveCount(0)
    await expect(
      syncRow(page, tr, "Hua's iCloud").getByRole('progressbar', { name: tr('Photos') }),
    ).toBeVisible()
    // The name leads to the account's overview; the footer to the accounts.
    await expect(
      syncRow(page, tr, "Hua's iCloud").getByRole('link', { name: "Hua's iCloud" }),
    ).toHaveAttribute('href', '/settings/accounts/a_hua')
    await panel.getByRole('link', { name: tr('iCloud accounts') }).click()
    await expect(page).toHaveURL(/\/settings\/accounts$/)
    await expect(syncPanel(page, tr)).toHaveCount(0)
  })

  test("offers nothing to start while an account's folders move", async ({ page }) => {
    await open(page, '/', 'super-admin', 'move-moving')
    await openSyncStatus(page, tr)
    const row = syncRow(page, tr, "Ming's iCloud")
    await expect(row.getByText(tr('Moving folders'), { exact: true })).toBeVisible()
    await expect(row.getByRole('button')).toHaveCount(0)
  })

  test('starts a sync now and shows its progress in place, without closing', async ({ page }) => {
    await open(page, '/', 'super-admin')
    await openSyncStatus(page, tr)
    const row = syncRow(page, tr, "Ming's iCloud")
    await row.getByRole('button', { name: tr('Sync now') }).click()
    await expect(
      page.getByText(tr('{name} started syncing', { name: "Ming's iCloud" }), { exact: true }),
    ).toBeVisible()
    await expect(row.getByText(tr('Syncing', undefined, 'status'), { exact: true })).toBeVisible()
    await expect(row.getByRole('button', { name: tr('Sync now') })).toHaveCount(0)
    await expect(syncPanel(page, tr)).toBeVisible()
  })

  test('takes "already running" as started: no error and no toast', async ({ page }) => {
    await open(page, '/?tweak=sync-started-elsewhere', 'super-admin')
    await openSyncStatus(page, tr)
    const row = syncRow(page, tr, "Ming's iCloud")
    const answer = page.waitForResponse(
      (r) => r.url().endsWith('/api/v1/accounts/a_ming/sync') && r.request().method() === 'POST',
    )
    await row.getByRole('button', { name: tr('Sync now') }).click()
    expect((await answer).status()).toBe(409)
    await expect(row.getByRole('button', { name: tr('Sync now') })).toBeEnabled()
    await expect(row.getByRole('alert')).toHaveCount(0)
    await expect(
      page.getByText(tr('{name} started syncing', { name: "Ming's iCloud" }), { exact: true }),
    ).toHaveCount(0)
  })

  test('syncs all the accounts that can start, and says what is left', async ({ page }) => {
    const started: string[] = []
    page.on('request', (request) => {
      const path = new URL(request.url()).pathname
      if (request.method() === 'POST' && /\/accounts\/[^/]+\/sync$/.test(path)) started.push(path)
    })
    await open(page, '/', 'super-admin')
    const panel = await openSyncStatus(page, tr)
    await panel.getByRole('button', { name: tr('Sync all') }).click()
    // Only Ming's iCloud could start: Hua's runs, Meiling's needs someone, the old one is off.
    await expect(
      page.getByText(
        tr('{done}, {count} more need attention first', {
          done: tr('Started syncing {count} accounts', { count: 1 }),
          count: 1,
        }),
        { exact: true },
      ),
    ).toBeVisible()
    expect(started).toEqual(['/api/v1/accounts/a_ming/sync'])
    // Nothing else can start now: the button is off and the header says why.
    await expect(panel.getByRole('button', { name: tr('Sync all') })).toBeDisabled()
    await expect(
      panel.getByText(
        tr('{details}, none can start now', {
          details: `${tr('{count} syncing', { count: 2 })}、${tr('{count} need attention first', { count: 1 })}`,
        }),
      ),
    ).toBeVisible()
  })

  test('syncs every fine account at once', async ({ page }) => {
    await open(page, '/?tweak=sync-all-fine', 'super-admin')
    const button = syncButton(page, tr)
    await expect(button).toHaveAccessibleName(tr('Sync status'))
    await expect(button.locator('svg')).toHaveCount(1)
    await expect(button).not.toHaveAttribute('data-sync-alert', 'true')
    const panel = await openSyncStatus(page, tr)
    await panel.getByRole('button', { name: tr('Sync all') }).click()
    await expect(
      page.getByText(tr('Started syncing {count} accounts', { count: 3 }), { exact: true }),
    ).toBeVisible()
    await expect(panel.getByRole('button', { name: tr('Sync now') })).toHaveCount(0)
    // The ring counts until listing is done.
    await expect(button.locator('svg[data-ring]')).toHaveCount(1)
  })

  test('holds "Retry" while Apple asked to slow down, and says until when', async ({ page }) => {
    await page.clock.install()
    await open(page, '/?tweak=sync-throttled', 'super-admin')
    const panel = await openSyncStatus(page, tr)
    const hua = syncRow(page, tr, "Hua's iCloud")
    await expect(
      hua.getByText(
        tr('Apple asked to slow down, so this sync stopped. The next one tries again.'),
      ),
    ).toBeVisible()
    const retry = hua.getByRole('button', { name: tr('Retry') })
    await expect(retry).toBeDisabled()
    await expect(hua.getByText(retryAfter)).toBeVisible()
    // Photos done, files under way; "Sync all" has nothing it can start.
    const ming = syncRow(page, tr, "Ming's iCloud")
    await expect(ming.getByText(tr('Done, {n} items', { n: 12 }))).toBeVisible()
    await expect(ming.getByRole('progressbar', { name: tr('Files') })).toHaveAttribute(
      'aria-valuetext',
      '120 / 860',
    )
    await expect(panel.getByRole('button', { name: tr('Sync all') })).toBeDisabled()
    // Once the wait is over (no event says so), "Retry" may be pressed.
    await page.clock.fastForward('14:00')
    await expect(retry).toBeEnabled()
    await expect(hua.getByText(retryAfter)).toHaveCount(0)
  })

  test('says "in a while" when Apple named no time', async ({ page }) => {
    await open(page, '/?tweak=sync-throttled-no-time', 'super-admin')
    await openSyncStatus(page, tr)
    const hua = syncRow(page, tr, "Hua's iCloud")
    await expect(hua.getByRole('button', { name: tr('Retry') })).toBeDisabled()
    await expect(hua.getByText(tr('Retry in a while.'), { exact: true })).toBeVisible()
  })

  test('learns of a wait from a refusal, in the row and not as an error', async ({ page }) => {
    await open(page, '/?tweak=sync-throttled-unlisted', 'super-admin')
    await openSyncStatus(page, tr)
    const ming = syncRow(page, tr, "Ming's iCloud")
    const retry = ming.getByRole('button', { name: tr('Retry') })
    await retry.click()
    await expect(retry).toBeDisabled()
    await expect(ming.getByText(retryAfter)).toBeVisible()
    await expect(ming.getByRole('alert')).toHaveCount(0)
  })

  test("the account's own Retry says how long to wait when the server refuses", async ({
    page,
  }) => {
    await open(page, '/settings/accounts/a_hua?tweak=sync-throttled', 'super-admin')
    await page.getByRole('button', { name: tr('Retry'), exact: true }).click()
    await expect(
      page.getByRole('alert').filter({
        hasText: textPattern(
          tr,
          'Apple asked to slow down. Wait {minutes} minutes before syncing this account again; trying sooner only makes the wait longer.',
          ['minutes'],
        ),
      }),
    ).toBeVisible()
  })

  test('says so while a run waits for Apple', async ({ page }) => {
    await page.clock.install()
    await open(page, '/?tweak=sync-waiting', 'super-admin')
    await openSyncStatus(page, tr)
    const ming = syncRow(page, tr, "Ming's iCloud")
    const line = ming.getByText(tr('Apple asked to slow down; it goes on by itself shortly'))
    await expect(line).toBeVisible()
    await page.clock.fastForward('02:30')
    await expect(line).toHaveCount(0)
  })

  test('shows a viewer the states only', async ({ page }) => {
    await open(page, '/?tweak=sync-viewer', 'user')
    const panel = await openSyncStatus(page, tr)
    await expect(panel.getByRole('listitem')).toHaveCount(2)
    await expect(panel.getByRole('button', { name: tr('Sync now') })).toHaveCount(0)
    await expect(panel.getByRole('button', { name: tr('Sync all') })).toHaveCount(0)
    await expect(panel.getByRole('link', { name: tr('Sign in again') })).toHaveCount(0)
    await expect(panel.getByText(tr('Viewer'), { exact: true })).toHaveCount(2)
    await expect(
      panel.getByText(tr("You're a viewer: only owners and administrators can start a sync")),
    ).toBeVisible()
    await expect(
      syncRow(page, tr, "Meiling's iCloud").getByText(
        textPattern(tr, 'Paused since {date}; the owner, {owner}, has been told', [
          'date',
          'owner',
        ]),
      ),
    ).toBeVisible()
  })

  test('is not there for someone who sees no iCloud account', async ({ page }) => {
    await open(page, '/?tweak=no-accounts', 'user')
    await expect(page.getByRole('main')).toBeVisible()
    await expect(avatarButton(page, tr)).toBeVisible()
    await expect(syncButton(page, tr)).toHaveCount(0)
  })

  test('opens one panel at a time with the bell and the avatar', async ({ page }) => {
    await open(page, '/', 'super-admin')
    await openSyncStatus(page, tr)
    await page.getByRole('button', { name: new RegExp(`^${tr('Notifications')}`) }).click()
    await expect(page.getByRole('dialog', { name: tr('Notifications') })).toBeVisible()
    await expect(syncPanel(page, tr)).toHaveCount(0)
    await openSyncStatus(page, tr)
    await expect(page.getByRole('dialog', { name: tr('Notifications') })).toHaveCount(0)
    // Esc closes it and gives the focus back to the button.
    await page.keyboard.press('Escape')
    await expect(syncPanel(page, tr)).toHaveCount(0)
    await expect(syncButton(page, tr)).toBeFocused()
  })

  test('lines up with the capsule of the bell and the avatar', async ({ page }) => {
    await open(page, '/', 'super-admin')
    const panel = await openSyncStatus(page, tr)
    const box = await panel.boundingBox()
    const capsule = await page.locator('[data-glass-capsule]').boundingBox()
    expect(box && capsule).toBeTruthy()
    if (!box || !capsule) return
    expect(Math.abs(box.x + box.width - (capsule.x + capsule.width))).toBeLessThanOrEqual(1)
    expect(Math.round(box.width)).toBe(420)
  })

  test('follows the runs through the event stream', async ({ page }) => {
    await page.clock.install()
    await open(page, '/', 'super-admin')
    await openSyncStatus(page, tr)
    const bar = syncRow(page, tr, "Hua's iCloud").getByRole('progressbar', { name: tr('Photos') })
    const before = Number(await bar.getAttribute('aria-valuenow'))
    await page.clock.runFor(60_000)
    await expect
      .poll(async () => Number(await bar.getAttribute('aria-valuenow')))
      .toBeGreaterThan(before)
    // Hua's first sync ends: the row is fine again and the ring is gone.
    await page.clock.fastForward('20:00')
    await page.clock.runFor(5_000)
    const hua = syncRow(page, tr, "Hua's iCloud")
    await expect(hua.getByRole('button', { name: tr('Sync now') })).toBeVisible()
    await expect(syncButton(page, tr).locator('svg[data-ring]')).toHaveCount(0)
  })

  test('is on the files pages too', async ({ page }) => {
    await open(page, '/files/drives/a_ming', 'super-admin')
    const panel = await openSyncStatus(page, tr)
    await expect(panel.getByRole('listitem')).toHaveCount(4)
  })
})

test.describe('the top bar with the sync status, in English at 768 px', () => {
  test.use({ locale: 'en-US', viewport: { width: 768, height: 1024 } })

  test('fits: the search field narrows to 176 px below 800 px', async ({ page }) => {
    await open(page, '/', 'super-admin')
    await expect(page.getByRole('navigation', { name: 'Main' })).toBeVisible()
    await expectNoHorizontalScroll(page)
    const capsule = await page.locator('header [data-glass-capsule]').boundingBox()
    expect((capsule?.x ?? 0) + (capsule?.width ?? 0)).toBeLessThanOrEqual(768 - 20 + 1)
    const search = page.getByRole('search').locator('..')
    expect(Math.round((await search.boundingBox())?.width ?? 0)).toBeGreaterThanOrEqual(176)
  })
})
