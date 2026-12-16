import { enT, test, zhT, type Translate } from './fixtures'
import {
  accountFilter,
  closingTheViewerShowsTheLastItem,
  download,
  emptyStates,
  keyboardOnly,
  removalByAViewer,
  removalByTheOwner,
  removalByTheSuperAdministrator,
  scrollComesBack,
  scrubberJumpKeepsTilesInPlace,
  selectingWithThePointer,
  tabsPastTheGrid,
  timelineShows,
  viewerReturnShowsLastViewed,
} from './timeline-flows'

function flows(tr: Translate) {
  test('shows the photos by day, light enough at any size', ({ page }) => timelineShows(page, tr))
  test('works from the keyboard alone', ({ page }) => keyboardOnly(page, tr))
  test('lets Tab move on through the days, however slowly it is pressed', ({ page }) =>
    tabsPastTheGrid(page, tr))
  test('jumps with the scrubber and keeps tiles in place as days above load', ({ page }) =>
    scrubberJumpKeepsTilesInPlace(page, tr))
  test('comes back to the same place on back and forward', ({ page }) => scrollComesBack(page, tr))
  test('brings the item the viewer showed last into view', ({ page }) =>
    viewerReturnShowsLastViewed(page, tr))
  test('closing the viewer after stepping on shows the item it showed last', ({ page }) =>
    closingTheViewerShowsTheLastItem(page, tr))
  test('filters by account, listing only accounts the user sees', ({ page }) =>
    accountFilter(page, tr))
  test('selects with clicks, shift, a drag and a whole day', ({ page }) =>
    selectingWithThePointer(page, tr))
  test('lets the owner remove photos from the vault', ({ page }) => removalByTheOwner(page, tr))
  test('shows a viewer why removing is unavailable, and the mock refuses it', ({ page }) =>
    removalByAViewer(page, tr))
  test('keeps the super administrator from removing another account’s photos', ({ page }) =>
    removalByTheSuperAdministrator(page, tr))
  test('downloads the chosen items as one archive', ({ page }) => download(page, tr))
  test('says what to do with no account, and before the first sync', ({ page }) =>
    emptyStates(page, tr))
}

test.describe('the timeline', () => {
  flows(zhT)
})

test.describe('the timeline, dark', () => {
  test.use({ colorScheme: 'dark' })
  test('shows the photos by day', ({ page }) => timelineShows(page, zhT))
  test('selects, with the bar and the day checkboxes', ({ page }) =>
    selectingWithThePointer(page, zhT))
  test('shows a viewer why removing is unavailable', ({ page }) => removalByAViewer(page, zhT))
  test('says what to do with no account', ({ page }) => emptyStates(page, zhT))
})

test.describe('the timeline in English', () => {
  test.use({ locale: 'en-US' })
  flows(enT)
})

// The mock's library is generated around today, so every day lays it out
// differently. On these days coming back once landed elsewhere: the viewer's
// item was judged off screen at the width before the scrubber took its room
// (29 November), and an item in a group whose height was remembered stayed at
// its estimate when the group's rows arrived (19 and 20 October).
test.describe('the timeline on days that once moved it', () => {
  for (const day of ['2026-10-19', '2026-10-20', '2026-11-29']) {
    test(`comes back to the same place on ${day}`, async ({ page }) => {
      await page.clock.install({ time: new Date(`${day}T10:00:00+08:00`) })
      await scrollComesBack(page, zhT)
    })
  }
  test.describe('in English', () => {
    test.use({ locale: 'en-US' })
    test('comes back to the same place on 2026-11-29', async ({ page }) => {
      await page.clock.install({ time: new Date('2026-11-29T10:00:00+08:00') })
      await scrollComesBack(page, enT)
    })
  })
})
