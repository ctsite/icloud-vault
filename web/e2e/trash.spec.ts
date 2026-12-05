import { callApi, morning } from './admin-api'
import { expect, expectNoHorizontalScroll, open, scan, test, zhT, enT } from './fixtures'
import {
  choose,
  dayBuckets,
  dayHeading,
  emptyFlow,
  grid,
  removeFromReviewFlow,
  restoreAndClearFlow,
  itemIds,
  leftFlow,
  listedFlow,
  toastText,
} from './trash-flows'

test.describe('the trash', () => {
  test('lists what was removed by day, who removed it, and the days left', async ({ page }) => {
    await listedFlow(page, zhT)
    await scan(page)
  })

  test('empties the trash after asking, and says how things get here', async ({ page }) => {
    await emptyFlow(page, zhT)
    await scan(page)
    // The figures follow: no count beside the trash in the vault any more.
    await page.goto('/settings/vault')
    await expect(page.getByRole('link', { name: zhT('Trash'), exact: true })).toBeVisible()
  })

  test('shows removals as they happen, with the figures in the vault', async ({ page }) => {
    await page.clock.install({ time: morning })
    await open(page, '/settings/vault', 'user')
    const row = page.getByRole('link', { name: zhT('Trash'), exact: true })
    await expect(row).toBeVisible()
    const ids = await itemIds(page, 'limit=2')
    const removed = await callApi(page, 'POST', '/library/remove', { ids })
    expect(removed.status).toBe(200)
    await page.reload()
    await expect(page.getByRole('link', { name: new RegExp(`^${zhT('Trash')}`) })).toContainText(
      zhT('{n} items', { n: 2 }),
    )
    await page.getByRole('link', { name: new RegExp(`^${zhT('Trash')}`) }).click()
    await expect(dayHeading(page, zhT('Removed today'))).toBeVisible()
    await expect(
      page.getByText(zhT('{people}, {accounts}', { people: 'Hua Wang', accounts: "Hua's iCloud" })),
    ).toBeVisible()
    await expect(page.getByText(zhT('{n} days left', { n: 30 }), { exact: true })).toHaveCount(3)
    // The owner may empty their own trash.
    await page.getByRole('button', { name: zhT('Empty the trash') }).click()
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: zhT('Empty the trash') })
      .click()
    await expect(toastText(page, zhT('Cleared {n} items', { n: 2 }))).toBeVisible()
    await expect(page.getByRole('heading', { name: zhT('The trash is empty') })).toBeVisible()
  })

  test('records removing and clearing in the audit log', async ({ page }) => {
    await page.clock.install({ time: morning })
    await open(page, '/trash', 'super-admin', 'trash-filled')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Trash') })).toBeVisible()
    const ids = await itemIds(page, 'accounts=a_ming&inIcloud=true&limit=1')
    await callApi(page, 'POST', '/library/remove', { ids })
    await callApi(page, 'POST', '/library/empty-trash', { accounts: ['a_ming'] })
    await page.goto('/settings/audit')
    await expect(
      page.getByText(
        zhT('{actor} removed {count} item of {account} from the vault.', {
          actor: 'Ming Wang',
          count: 1,
          account: "Ming's iCloud",
        }),
      ),
    ).toBeVisible()
    await expect(
      page.getByText(
        zhT('{actor} cleared {count} items of {account} from the trash.', {
          actor: 'Ming Wang',
          count: 6,
          account: "Ming's iCloud",
        }),
      ),
    ).toBeVisible()
  })

  test('deletes items from the NAS once their trash days have passed', async ({ page }) => {
    await page.clock.install({ time: morning })
    await open(page, '/trash', 'super-admin', 'trash-filled')
    await expect(page.getByText(zhT('{n} items', { n: 9 }), { exact: true })).toBeVisible()
    await page.clock.fastForward(18 * 86_400_000)
    await page.reload()
    await expect(page.getByRole('heading', { level: 1, name: zhT('Trash') })).toBeVisible()
    await expect(page.getByText(zhT('{n} items', { n: 5 }), { exact: true })).toBeVisible()
    await expect(page.getByText(zhT('{n} items', { n: 9 }), { exact: true })).toHaveCount(0)
    await expect(page.getByText(zhT('{n} days left', { n: 12 }), { exact: true })).toHaveCount(6)
  })
})

test.describe('the trash and who may change it', () => {
  test('a viewer sees the trash of an account they view but cannot clear it, and is told why', async ({
    page,
  }) => {
    await page.clock.install({ time: morning })
    // Meiling views Ming's account and owns her own.
    await open(page, '/trash', 'admin', 'trash-filled')
    await page.getByRole('button', { name: zhT('Empty the trash') }).click()
    const dialog = page.getByRole('alertdialog', { name: zhT('Empty the trash?') })
    await expect(dialog).toContainText(
      zhT(
        "The {n} items in the trash are deleted from the NAS and can't be restored. Photos in iCloud aren't affected.",
        { n: 9 },
      ),
    )
    await expect(dialog).toContainText(
      zhT(
        '{n} more items belong to iCloud accounts you only view; they stay in the trash for their owner to decide.',
        { n: 5 },
      ),
    )
    await scan(page)
    await dialog.getByRole('button', { name: zhT('Empty the trash') }).click()
    await expect(toastText(page, zhT('Cleared {n} items', { n: 9 }))).toBeVisible()
    // Ming's five stay, and nothing here may clear them.
    await expect(dayHeading(page, zhT('Removed today'))).toBeVisible()
    const empty = page.getByRole('button', { name: zhT('Empty the trash') })
    await expect(empty).toBeDisabled()
    await expect(empty).toHaveAccessibleDescription(
      zhT("Only the account's owner can clear its trash."),
    )
    await scan(page)

    // The API refuses too, whatever the page offers.
    const his = await itemIds(page, 'area=trash&accounts=a_ming')
    expect(his).toHaveLength(5)
    for (const path of ['/library/restore', '/library/purge']) {
      const refused = await callApi(page, 'POST', path, { ids: his })
      expect([path, refused.status, refused.body?.code]).toEqual([
        path,
        403,
        'library.trash_forbidden',
      ])
    }
    const named = await callApi(page, 'POST', '/library/empty-trash', { accounts: ['a_ming'] })
    expect(named.status).toBe(403)
    const removing = await callApi(page, 'POST', '/library/remove', {
      ids: await itemIds(page, 'accounts=a_ming&limit=1'),
    })
    expect([removing.status, removing.body?.code]).toEqual([403, 'library.remove_forbidden'])
  })

  test("the super administrator can't clear an account he only views", async ({ page }) => {
    await page.clock.install({ time: morning })
    // Ming is a viewer of Meiling's account: as for anyone, her trash is hers to clear.
    await open(page, '/trash?account=a_meiling', 'super-admin', 'trash-filled')
    await expect(
      page.getByText(zhT('Showing {account} only.', { account: "Meiling's iCloud" })),
    ).toBeVisible()
    const empty = page.getByRole('button', { name: zhT('Empty the trash') })
    await expect(empty).toBeDisabled()
    await expect(empty).toHaveAccessibleDescription(
      zhT("Only the account's owner can clear its trash."),
    )
    const hers = await itemIds(page, 'area=trash&accounts=a_meiling')
    const refused = await callApi(page, 'POST', '/library/purge', { ids: hers.slice(0, 1) })
    expect(refused.status).toBe(403)
    await scan(page)
  })

  test("a user's trash shows only their accounts, also by a direct address", async ({ page }) => {
    await open(page, '/trash?account=a_meiling', 'user')
    await expect(page.getByRole('heading', { name: zhT('The trash is empty') })).toBeVisible()
    await expect(
      page.getByText(zhT('Showing {account} only.', { account: "Meiling's iCloud" })),
    ).toHaveCount(0)
    const hers = await callApi(page, 'GET', '/library/assets?area=trash&accounts=a_meiling')
    expect((hers.body as unknown as { items: unknown[] }).items).toEqual([])
    await scan(page)
  })

  test('works by keyboard: emptying the trash', async ({ page }) => {
    await page.clock.install({ time: morning })
    await open(page, '/trash', 'super-admin', 'trash-filled')
    await expect(page.getByRole('heading', { level: 1, name: zhT('Trash') })).toBeVisible()
    const empty = page.getByRole('button', { name: zhT('Empty the trash') })
    for (
      let i = 0;
      i < 40 && !(await empty.evaluate((el) => el === document.activeElement));
      i += 1
    ) {
      await page.keyboard.press('Tab')
    }
    await expect(empty).toBeFocused()
    await page.keyboard.press('Enter')
    const dialog = page.getByRole('alertdialog', { name: zhT('Empty the trash?') })
    await expect(dialog.getByRole('button', { name: zhT('Cancel') })).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(dialog).toHaveCount(0)
    await expect(empty).toBeFocused()
    await page.keyboard.press('Enter')
    await page.keyboard.press('Tab')
    await expect(dialog.getByRole('button', { name: zhT('Empty the trash') })).toBeFocused()
    await page.keyboard.press('Enter')
    // Ming's five are cleared; Meiling's stay, so the button is off and focus goes to the heading.
    await expect(toastText(page, zhT('Cleared {n} items', { n: 5 }))).toBeVisible()
    await expect(empty).toBeDisabled()
    await expect(page.getByRole('heading', { level: 1, name: zhT('Trash') })).toBeFocused()
  })

  test('fits 1024 and 768 px without scrolling sideways', async ({ page }) => {
    for (const width of [1024, 768]) {
      await page.setViewportSize({ width, height: 900 })
      await open(page, '/trash', 'super-admin', 'trash-filled')
      await expect(page.getByRole('heading', { level: 1, name: zhT('Trash') })).toBeVisible()
      await expectNoHorizontalScroll(page)
      await open(page, '/left-icloud', 'super-admin')
      await expect(page.getByRole('button', { name: zhT('Select'), exact: true })).toBeVisible()
      await expectNoHorizontalScroll(page)
    }
  })
})

test.describe('recently deleted in iCloud', () => {
  test('lists the last 30 days by the day photos left, for one account or all', async ({
    page,
  }) => {
    await leftFlow(page, zhT)
    await scan(page)
  })

  test("the trash and this list ask for the browser's days, on both of their requests", async ({
    page,
  }) => {
    const asked: URL[] = []
    page.on('request', (request) => {
      const url = new URL(request.url())
      if (/\/api\/v1\/library\/(assets|buckets)$/.test(url.pathname)) asked.push(url)
    })
    await open(page, '/trash', 'super-admin')
    await expect(page.locator('[data-index]').first()).toBeVisible()
    await open(page, '/left-icloud', 'super-admin')
    await expect(page.locator('[data-index]').first()).toBeVisible()
    const browser = await page.evaluate(() => {
      const now = new Date()
      const from = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 29)
      const pad = (n: number) => String(n).padStart(2, '0')
      return {
        offset: String(-now.getTimezoneOffset()),
        from: `${String(from.getFullYear())}-${pad(from.getMonth() + 1)}-${pad(from.getDate())}`,
      }
    })
    const trash = asked.filter((url) => url.searchParams.get('area') === 'trash')
    const left = asked.filter((url) => url.searchParams.get('order') === 'left')
    for (const list of [trash, left]) {
      expect(new Set(list.map((url) => url.pathname.split('/').pop()))).toEqual(
        new Set(['assets', 'buckets']),
      )
      for (const url of list) expect(url.searchParams.get('utcOffset')).toBe(browser.offset)
    }
    for (const url of left) expect(url.searchParams.get('from')).toBe(browser.from)
  })

  test('the account page leads here with the account chosen', async ({ page }) => {
    await open(page, '/settings/accounts/a_ming', 'super-admin', 'held-deletions')
    await page.getByRole('link', { name: zhT('View these photos') }).click()
    await expect(page).toHaveURL(/\/left-icloud\?account=a_ming$/)
    await expect(
      page.getByText(zhT('Showing {account} only.', { account: "Ming's iCloud" })),
    ).toBeVisible()
  })

  test('is never counted: no number on the way here', async ({ page }) => {
    await open(page, '/albums', 'super-admin')
    const albums = page.getByRole('link', { name: zhT('Recently deleted in iCloud') })
    // On Albums › Other: its name and what it is for, and no count.
    await expect(albums).toHaveText(
      zhT('Recently deleted in iCloud') +
        zhT(
          'Photos deleted in iCloud in the last 30 days that are still in the vault, to look at when you want to tidy up',
        ),
    )
    await open(page, '/settings/vault', 'super-admin')
    const me = page.getByRole('link', { name: zhT('Recently deleted in iCloud'), exact: true })
    await expect(me).toHaveText(zhT('Recently deleted in iCloud'))
    await expect(page.getByRole('navigation').first()).not.toContainText(
      zhT('Recently deleted in iCloud'),
    )
  })

  test('says when nothing left iCloud lately', async ({ page }) => {
    // Hua's account has nothing that left iCloud.
    await open(page, '/left-icloud', 'user')
    await expect(
      page.getByRole('heading', {
        name: zhT('No photos left iCloud in the last {days} days', { days: 30 }),
      }),
    ).toBeVisible()
    await expect(page.getByRole('button', { name: zhT('Select'), exact: true })).toHaveCount(0)
    await scan(page)
  })

  test('mirror mode puts the photos it held back in the trash, named as mirror mode', async ({
    page,
  }) => {
    await page.clock.install({ time: morning })
    await open(page, '/settings/accounts/a_ming', 'super-admin', 'held-deletions')
    await page.getByRole('button', { name: zhT('Confirm, delete them too') }).click()
    await page
      .getByRole('alertdialog')
      .getByRole('button', { name: zhT('Delete them too') })
      .click()
    await expect(
      page.getByText(zhT('The {n} photos went to the trash.', { n: '1,240' }), { exact: true }),
    ).toBeVisible()
    await page.goto('/trash?account=a_ming')
    await expect(dayHeading(page, zhT('Removed today'))).toBeVisible()
    await expect(
      page.getByText(
        zhT('{people}, {accounts}', {
          people: zhT('Followed iCloud'),
          accounts: "Ming's iCloud",
        }),
      ),
    ).toBeVisible()
    // Hidden photos among them are listed only after the password: the page counts what it lists.
    const [today] = await dayBuckets(page, 'area=trash&order=removed&accounts=a_ming')
    expect(today?.count).toBeGreaterThan(1_200)
    await expect(
      page.getByText(zhT('{n} items', { n: (today?.count ?? 0).toLocaleString('en') }), {
        exact: true,
      }),
    ).toBeVisible()
  })
})

test.describe('choosing in the trash and the review', () => {
  test('restores chosen items, and clears others after the question in the bar', async ({
    page,
  }) => {
    await restoreAndClearFlow(page, zhT)
  })

  test('removes chosen photos that left iCloud, which then wait in the trash', async ({ page }) => {
    await removeFromReviewFlow(page, zhT)
  })

  test("a viewer's choice of an account they only view cannot be restored, cleared or removed", async ({
    page,
  }) => {
    await page.clock.install({ time: morning })
    await open(page, '/trash', 'admin', 'trash-filled')
    await expect(dayHeading(page, zhT('Removed today'))).toBeVisible()
    // Ming's photos come first (removed today); Meiling only views his account.
    await choose(page, zhT, zhT('Trash'), [0, 5])
    const reason = zhT(
      '{n} of the chosen items belong to iCloud accounts you only view. Only the owner can restore or clear them.',
      { n: 1 },
    )
    for (const name of [zhT('Restore'), zhT('Clear now')]) {
      const button = page.getByRole('button', { name })
      await expect(button).toBeDisabled()
      await expect(button).toHaveAccessibleDescription(reason)
    }
    await scan(page)
    // Escape leaves selection mode; the page's button is back.
    await page.keyboard.press('Escape')
    await expect(page.getByRole('button', { name: zhT('Select'), exact: true })).toBeVisible()

    await open(page, '/left-icloud?account=a_ming', 'admin')
    await choose(page, zhT, zhT('Recently deleted in iCloud'), [0, 1])
    const remove = page.getByRole('button', { name: zhT('Remove from the vault') })
    await expect(remove).toBeDisabled()
    await expect(remove).toHaveAccessibleDescription(
      zhT(
        '{n} of the chosen photos belong to iCloud accounts you only view. Only the owner can remove them from the vault.',
        { n: 2 },
      ),
    )
    await scan(page)
  })

  test('works by keyboard: choosing and restoring in the trash', async ({ page }) => {
    await page.clock.install({ time: morning })
    await open(page, '/trash', 'super-admin', 'trash-filled')
    await expect(dayHeading(page, zhT('Removed today'))).toBeVisible()
    const select = page.getByRole('button', { name: zhT('Select'), exact: true })
    await select.focus()
    await page.keyboard.press('Enter')
    // Choosing starts on the grid's current photo.
    const first = grid(page, zhT('Trash')).locator('[data-index="0"]')
    await expect(first).toBeFocused()
    await page.keyboard.press('Space')
    await page.keyboard.press('ArrowRight')
    await page.keyboard.press('Space')
    await expect(page.getByText(zhT('{n} items selected', { n: 2 }))).toBeVisible()
    const restore = page.getByRole('button', { name: zhT('Restore') })
    for (
      let i = 0;
      i < 8 && !(await restore.evaluate((el) => el === document.activeElement));
      i += 1
    ) {
      await page.keyboard.press('Shift+Tab')
    }
    await expect(restore).toBeFocused()
    await page.keyboard.press('Shift+Tab')
    await expect(page.getByRole('button', { name: zhT('Clear now') })).toBeFocused()
    await page.keyboard.press('Enter')
    const question = page.getByRole('alertdialog')
    await expect(question.getByRole('button', { name: zhT('Cancel') })).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(question).toHaveCount(0)
    await expect(page.getByRole('button', { name: zhT('Clear now') })).toBeFocused()
    await page.keyboard.press('Tab')
    await expect(restore).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(toastText(page, zhT('Restored {n} items', { n: 2 }))).toBeVisible()
    await expect(page.getByRole('heading', { level: 1, name: zhT('Trash') })).toBeFocused()
  })

  test('works by keyboard: removing from the review', async ({ page }) => {
    await page.clock.install({ time: morning })
    await open(page, '/left-icloud?account=a_ming', 'super-admin')
    const title = zhT('Recently deleted in iCloud')
    await expect(page.getByRole('heading', { level: 1, name: title })).toBeVisible()
    await page.getByRole('button', { name: zhT('Select'), exact: true }).focus()
    await page.keyboard.press('Enter')
    await expect(grid(page, title).locator('[data-index="0"]')).toBeFocused()
    await page.keyboard.press('Space')
    const remove = page.getByRole('button', { name: zhT('Remove from the vault') })
    for (
      let i = 0;
      i < 8 && !(await remove.evaluate((el) => el === document.activeElement));
      i += 1
    ) {
      await page.keyboard.press('Shift+Tab')
    }
    await expect(remove).toBeFocused()
    await page.keyboard.press('Enter')
    const dialog = page.getByRole('alertdialog', {
      name: zhT('Remove {n} items from the vault?', { n: 1 }),
    })
    await expect(dialog.getByRole('button', { name: zhT('Cancel') })).toBeFocused()
    await page.keyboard.press('Tab')
    await expect(dialog.getByRole('button', { name: zhT('Move to the trash') })).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(
      toastText(page, zhT('{count} items moved to the trash', { count: 1 })),
    ).toBeVisible()
    await expect(page.getByRole('heading', { level: 1, name: title })).toBeFocused()
  })
})

for (const scheme of ['light', 'dark'] as const) {
  test.describe(`the trash pages, ${scheme}`, () => {
    test.use({ colorScheme: scheme })
    test('pass the accessibility scan in every state', async ({ page }) => {
      await page.clock.install({ time: morning })
      await open(page, '/trash', 'super-admin', 'trash-filled')
      await expect(dayHeading(page, zhT('Removed today'))).toBeVisible()
      await scan(page)
      await page.getByRole('button', { name: zhT('Select'), exact: true }).click()
      await expect(page.getByText(zhT('{n} items selected', { n: 0 }))).toBeVisible()
      await scan(page)
      await grid(page, zhT('Trash')).locator('[data-index="0"]').click()
      await page.getByRole('button', { name: zhT('Clear now') }).click()
      await expect(page.getByRole('alertdialog')).toBeVisible()
      await scan(page)
      await open(page, '/trash', 'super-admin', 'trash-empty')
      await expect(page.getByRole('heading', { name: zhT('The trash is empty') })).toBeVisible()
      await scan(page)
      await open(page, '/left-icloud?account=a_ming', 'super-admin')
      await expect(
        page.getByText(zhT('Showing {account} only.', { account: "Ming's iCloud" })),
      ).toBeVisible()
      await scan(page)
      await page.getByRole('button', { name: zhT('Select'), exact: true }).click()
      await expect(page.getByRole('button', { name: zhT('Remove from the vault') })).toBeDisabled()
      await scan(page)
      await grid(page, zhT('Recently deleted in iCloud')).locator('[data-index="0"]').click()
      await page.getByRole('button', { name: zhT('Remove from the vault') }).click()
      await expect(page.getByRole('alertdialog')).toBeVisible()
      await scan(page)
    })
  })
}

test.describe('the trash in English', () => {
  test.use({ locale: 'en-US' })

  test('lists what was removed', async ({ page }) => {
    await listedFlow(page, enT)
    await scan(page)
  })

  test('empties the trash', async ({ page }) => {
    await emptyFlow(page, enT)
  })

  test('reviews what left iCloud', async ({ page }) => {
    await leftFlow(page, enT)
    await scan(page)
  })

  test('restores and clears chosen items', async ({ page }) => {
    await restoreAndClearFlow(page, enT)
  })

  test('removes chosen photos that left iCloud', async ({ page }) => {
    await removeFromReviewFlow(page, enT)
  })
})
