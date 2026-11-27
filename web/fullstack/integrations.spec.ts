/**
 * Integrations against the real server, end to end: an administrator makes
 * an API token and a webhook on the integrations page, the repository's
 * example analysis service (examples/webhook-tagger) receives the signed
 * webhooks of a sync, reads each new photo with the token and writes labels
 * back; the website then finds the photos by those labels and shows them in
 * the viewer's info.
 */
import { callApi, expect, linkAccount, scan, setUpServer, syncNow, test, zhT } from './fixtures'
import { freePort } from './server'
import { startTagger, type Tagger } from './standins/tagger'

test.use({
  icloudOptions: { items: 30 },
  serverOptions: async ({ icloud }, provide) => {
    await provide({ env: icloud.env })
  },
})

test('a new photo reaches the example tagger, and its labels are searchable', async ({
  page,
  server,
  icloud,
}) => {
  test.setTimeout(150_000)
  await setUpServer(page, server)
  const account = await linkAccount(page, server, icloud, {
    name: "Ming's iCloud",
    folder: 'ming',
    firstRun: 'none',
  })
  // Before anything is labelled, the word finds nothing.
  expect(
    (await callApi<{ items: unknown[] }>(page, 'GET', '/library/assets?q=upright')).body.items,
  ).toHaveLength(0)

  // The token: reads the catalog, writes its annotations.
  await page.goto('/settings/integrations')
  await page.getByRole('button', { name: zhT('Create token') }).click()
  const tokenDialog = page.getByRole('dialog', { name: zhT('Create token') })
  await tokenDialog.getByLabel(zhT('Name')).fill('Example tagger')
  await tokenDialog.getByRole('checkbox', { name: /annotations:write/ }).check()
  await expect(tokenDialog.getByLabel(zhT('Namespace for its annotations'))).toHaveValue(
    'example-tagger',
  )
  await tokenDialog.getByRole('checkbox', { name: account.name }).check()
  await tokenDialog.getByRole('button', { name: zhT('Create token') }).click()
  const token = await page.getByLabel(zhT('The new token')).inputValue()
  expect(token).toMatch(/^icv_[A-Za-z0-9]{32}$/)
  await page.keyboard.press('Escape')

  let tagger: Tagger | null = null
  try {
    // The webhook needs the service's address before the service has the webhook's secret.
    const port = await freePort()
    const webhookUrl = `http://127.0.0.1:${port}/webhook`

    await page.getByRole('button', { name: zhT('Add webhook') }).click()
    const hook = page.getByRole('dialog', { name: zhT('Add webhook') })
    await hook.getByLabel(zhT('Name')).fill('Example tagger')
    await hook.getByLabel(zhT('Address')).fill(webhookUrl)
    await hook.getByRole('checkbox', { name: 'asset.added' }).check()
    await hook.getByRole('checkbox', { name: account.name }).check()
    await hook.getByRole('button', { name: zhT('Add webhook') }).click()
    const done = page.getByRole('dialog', {
      name: zhT('Added “{name}”', { name: 'Example tagger' }),
    })
    const secret = await done.getByLabel(zhT('Signing secret')).inputValue()
    expect(secret).toMatch(/^whsec_/)
    await done.getByRole('button', { name: zhT('Done') }).click()
    await scan(page)

    tagger = await startTagger({
      vaultUrl: server.url,
      token,
      secret,
      namespace: 'example-tagger',
      port,
    })

    // The first sync: each new photo is an `asset.added` event.
    await syncNow(page, account.id)
    await expect
      .poll(
        async () =>
          (await callApi<{ items: unknown[] }>(page, 'GET', '/library/assets?q=upright')).body.items
            .length,
        { timeout: 90_000, intervals: [500, 1_000, 2_000] },
      )
      .toBeGreaterThan(0)

    // The website finds them by the label, and the info says who wrote it.
    await page.goto('/search?q=upright')
    const results = page.getByRole('region', { name: zhT('Search results') })
    await expect(results.locator('[data-index]').first()).toBeVisible()
    await results.locator('[data-index="0"]').click()
    const info = page.getByRole('button', { name: zhT('Info'), exact: true })
    if ((await info.getAttribute('aria-pressed')) !== 'true') await info.click()
    const annotation = page.getByTestId('viewer-annotation').first()
    await expect(annotation).toContainText('upright')
    await expect(annotation).toContainText('Example tagger')

    // A face box written with the same token is drawn on the photo when asked for.
    const shown = new URL(page.url()).pathname.split('/').pop() ?? ''
    const written = await page.request.put(`/api/v1/assets/${shown}/annotations/example-tagger`, {
      headers: { Authorization: `Bearer ${token}` },
      data: {
        labels: ['upright'],
        faces: [{ box: { x: 0.25, y: 0.2, width: 0.3, height: 0.4 }, name: 'Ming' }],
      },
    })
    expect(written.status(), await written.text()).toBe(200)
    await page.reload()
    const infoAgain = page.getByRole('button', { name: zhT('Info'), exact: true })
    if ((await infoAgain.getAttribute('aria-pressed')) !== 'true') await infoAgain.click()
    await expect(page.getByTestId('viewer-annotation').first()).toContainText(
      zhT('{n} faces', { n: '1', count: 1 }),
    )
    await expect(page.getByTestId('viewer-box')).toHaveCount(0)
    await page.getByRole('switch', { name: zhT('Show face boxes on the photo') }).click()
    await expect(page.getByTestId('viewer-box')).toHaveCount(1)
    await expect(page.getByTestId('viewer-box')).toContainText('Ming')

    // The webhook's log shows the deliveries, answered with 2xx.
    const hooks = await callApi<{ items: { id: string }[] }>(page, 'GET', '/webhooks')
    const hookId = hooks.body.items[0]?.id ?? ''
    const deliveries = await callApi<{ items: { state: string; lastStatus: number | null }[] }>(
      page,
      'GET',
      `/webhooks/${hookId}/deliveries`,
    )
    expect(deliveries.body.items.some((d) => d.state === 'delivered')).toBe(true)
    await page.goto('/settings/integrations')
    await expect(page.getByText(/^2\d\d$/).first()).toBeVisible()
  } finally {
    await tagger?.stop()
  }
})
