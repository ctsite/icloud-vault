import { test } from './fixtures'
import {
  hiddenTabLoads,
  noFramesStillLoads,
  signInDrawsNoBlank,
  barsBeforeData,
  barsStayWhenAccountsArrive,
  barsMatchTheRealOnes,
  firstPaintIsTheFrame,
  gridPlaceholdersBeforeData,
  picturesByAddress,
  reactKeepsTheFrame,
  signedOutSeesNoGrid,
  signingOutForgets,
  thumbnailsAfterRetry,
} from './loading-flows'

for (const scheme of ['light', 'dark'] as const) {
  test.describe(`loading, ${scheme}`, () => {
    test.use({ colorScheme: scheme })

    test('the first paint is the photo pages’ frame, before any script', async ({ page }) => {
      await firstPaintIsTheFrame(page, scheme)
    })

    test('React draws the same frame in the same places while the session loads', async ({
      page,
    }) => {
      await reactKeepsTheFrame(page)
    })

    test('the grid shows its placeholders under the light, then the photos', async ({ page }) => {
      await gridPlaceholdersBeforeData(page, false)
    })

    test('the sign-in page is plain, the viewer black, the files only the bar', async ({
      page,
    }) => {
      await picturesByAddress(page)
    })
  })
}

test('the frame’s bars are where the top bar’s capsules will be', async ({ page }) => {
  await barsMatchTheRealOnes(page, false)
})

test('a browser signed out never shows a photo grid', async ({ page }) => {
  await signedOutSeesNoGrid(page)
})

test('signing out makes the next first paint the plain one', async ({ page }) => {
  await signingOutForgets(page)
})

// Known issue: on a slower machine, while only the list's request fails on
// the network and every other request gets through, the page keeps
// reloading everything and the grid never shows its error.
test.fixme('thumbnails show after the list failed to load and came back', async ({ page }) => {
  await thumbnailsAfterRetry(page)
})

test.describe('loading, with motion reduced', () => {
  test.use({ reducedMotion: 'reduce' })

  test('the frame and the placeholders stand still', async ({ page }) => {
    await firstPaintIsTheFrame(page, 'light', true)
  })

  test('the grid’s placeholders stand still', async ({ page }) => {
    await gridPlaceholdersBeforeData(page, true)
  })
})

test('the real bars come first, usable while the grid waits for its data', async ({ page }) => {
  await barsBeforeData(page, false)
})

test('for a user who saw Files, nothing in the bars moves when the accounts arrive', async ({
  page,
}) => {
  await barsStayWhenAccountsArrive(page, false)
})

test('a tab opened in the background still gets its page', async ({ page }) => {
  await hiddenTabLoads(page)
})

test('a tab whose frames do not come still gets its page', async ({ page }) => {
  await noFramesStillLoads(page)
})

test('signing in draws the photos with the bars, never an empty page between', async ({ page }) => {
  await signInDrawsNoBlank(page)
})
