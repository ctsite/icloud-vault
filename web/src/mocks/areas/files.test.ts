import { describe, expect, it } from 'vitest'

import { accountsApi } from '@/api/accounts'
import { api, apiRequest } from '@/api/client'
import { ApiError } from '@/api/errors'
import { filesApi } from '@/api/files'
import type { AccountList, FolderPage, VaultSummary } from '@/api/types'
import { setupMockApi } from '@/test/server'

const mock = setupMockApi()

async function as(scenario: 'user' | 'admin' | 'super-admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  await api.session.get()
}

async function failure(promise: Promise<unknown>): Promise<ApiError> {
  try {
    await promise
  } catch (error) {
    if (error instanceof ApiError) return error
    throw error
  }
  throw new Error('expected a refusal')
}

const byName = { sort: 'name', order: 'asc' } as const

/** A folder of Ming's drive by its path from the top level. */
async function folderAt(...names: string[]): Promise<FolderPage> {
  let page = await filesApi.folder('fr_ming', byName, null)
  for (const name of names) {
    const next = page.items.find((i) => i.name === name)
    if (!next) throw new Error(`no ${name}`)
    page = await filesApi.folder(next.id, byName, null)
  }
  return page
}

describe('the drives', () => {
  it('lists the drives whose files the user sees, also those not turned on', async () => {
    // The super administrator too: the files of own accounts, not of the ones only managed.
    await as('super-admin')
    const locations = await filesApi.locations()
    expect(locations.drives.map((d) => [d.accountId, d.state])).toEqual([
      ['a_ming', 'ok'],
      ['a_ming_old', 'off'],
    ])
    expect(locations.drives.find((d) => d.accountId === 'a_ming')?.rootId).toBe('fr_ming')
    expect(locations.trash.count).toBe(3)
    expect(locations.leftIcloud.count).toBe(5)
  })

  it('leaves out an account whose photos only a viewer sees', async () => {
    await as('admin')
    const locations = await filesApi.locations()
    expect(locations.drives.map((d) => d.accountId)).toEqual(['a_meiling'])
    expect((await failure(filesApi.folder('fr_ming', byName, null))).status).toBe(404)
    // Given the files too, the viewer sees them.
    await as('admin', 'files-viewer')
    expect((await filesApi.locations()).drives.map((d) => d.accountId)).toEqual([
      'a_meiling',
      'a_ming',
    ])
  })

  it('carries the files on the accounts for those who see them, and who sees them', async () => {
    await as('admin', 'files-viewer')
    const list = await apiRequest<AccountList>('GET', '/accounts')
    const ming = list.items.find((a) => a.id === 'a_ming')
    expect(ming?.files?.state).toBe('ok')
    expect(ming?.fileViewers).toEqual(['u_meiling'])
    await as('admin')
    const again = await apiRequest<AccountList>('GET', '/accounts')
    expect(again.items.find((a) => a.id === 'a_ming')?.files).toBeNull()
  })
})

describe('a folder', () => {
  it('lists folders first, names as the Finder compares them, and pages', async () => {
    await as('super-admin')
    const top = await folderAt()
    expect(top.folder.name).toBe("Ming's iCloud")
    expect(top.items.slice(0, 3).map((i) => i.name)).toEqual(['Desktop', 'Documents', 'Downloads'])
    expect(top.items.at(-1)?.name).toBe('Home network settings.txt')
    const taxes = await folderAt('Documents', 'Taxes')
    expect(taxes.folder.path.map((c) => c.name)).toEqual(["Ming's iCloud", 'Documents'])
    // The trash is left out; what left iCloud stays where it was.
    expect(taxes.items.some((i) => i.name === '2019 tax draft.numbers')).toBe(false)
    const statement = taxes.items.find((i) => i.name === 'Mortgage interest statement.pdf')
    expect(statement?.inIcloud).toBe(false)
    const scans = await folderAt('Scans', '2026')
    expect(scans.total).toBe(1_912)
    expect(scans.items).toHaveLength(200)
    expect(scans.next).toBe('o200')
    const second = await filesApi.folder(scans.folder.id, byName, scans.next)
    expect(second.items[0]?.name).toBe('Scan 2026 0201.pdf')
  })

  it('sorts by size, largest first by default', async () => {
    await as('super-admin')
    const taxes = await folderAt('Documents', 'Taxes')
    const bySize = await filesApi.folder(taxes.folder.id, { sort: 'size', order: 'desc' }, null)
    const files = bySize.items.filter((i) => i.kind === 'file')
    expect(files[0]?.name).toBe('Tax filing walkthrough.mov')
  })

  it('says what each file can be previewed as', async () => {
    await as('super-admin')
    const taxes = await folderAt('Documents', 'Taxes')
    const preview = Object.fromEntries(taxes.items.map((i) => [i.name, i.preview]))
    expect(preview['2024 income tax return.pdf']).toBe('pdf')
    expect(preview['Notes.txt']).toBe('text')
    expect(preview['Tax filing walkthrough.mov']).toBe('video')
    expect(preview['Donation receipt.heic']).toBe('image')
    expect(preview['Household budget.key']).toBe('none')
    const detail = await filesApi.item(taxes.items.find((i) => i.name === 'Notes.txt')?.id ?? '')
    expect(detail.textUrl).not.toBeNull()
    expect(detail.backupPath).toBe(
      '/icloud/ming/ming.wang@example.com/files/Documents/Taxes/Notes.txt',
    )
    const text = await filesApi.text(detail.textUrl ?? '')
    expect(text.text).toContain('tax return')
    expect(text.truncated).toBe(false)
  })
})

describe('archives', () => {
  it('asks first over 1,000 files or 2 GB, then hands out a link', async () => {
    await as('super-admin')
    const scans = await folderAt('Scans')
    const big = scans.items.find((i) => i.name === '2026')?.id ?? ''
    const estimate = await filesApi.zipEstimate([big])
    expect(estimate.files).toBe(1_912)
    expect(estimate.confirmRequired).toBe(true)
    const refused = await failure(filesApi.zip([big], false))
    expect(refused.code).toBe('files.zip_large')
    expect(refused.args.count).toBe(1_912)
    const started = await filesApi.zip([big], true)
    expect(started.filename).toBe('2026.zip')
    expect(started.url).toMatch(/^\/api\/v1\/files\/zip\//)
  })
})

describe('removing, the trash and restoring', () => {
  it('previews a removal with what is inside and what is only in the vault', async () => {
    await as('super-admin')
    const taxes = await folderAt('Documents', 'Taxes')
    const pick = (name: string) => taxes.items.find((i) => i.name === name)?.id ?? ''
    const preview = await filesApi.removePreview([
      pick('Withholding slips'),
      pick('Mortgage interest statement.pdf'),
      pick('Notes.txt'),
    ])
    expect(preview).toMatchObject({ items: 3, folders: 1, nested: 6, vaultOnly: 1 })
    expect(preview.vaultOnlyNames).toEqual(['Mortgage interest statement.pdf'])
  })

  it('moves a folder to the trash as one row and restores it whole', async () => {
    await as('super-admin')
    const taxes = await folderAt('Documents', 'Taxes')
    const slips = taxes.items.find((i) => i.name === 'Withholding slips')?.id ?? ''
    expect(await filesApi.remove([slips])).toEqual({ removed: 1, nested: 6, vaultOnly: 0 })
    const trash = await filesApi.trash([], null)
    const row = trash.items[0]
    expect(row?.name).toBe('Withholding slips')
    expect(row?.nested).toBe(6)
    expect(row?.originalPath.map((c) => c.name)).toEqual(["Ming's iCloud", 'Documents', 'Taxes'])
    expect((await failure(filesApi.folder(slips, byName, null))).status).toBe(404)
    expect(await filesApi.restore([slips])).toEqual({ restored: 1 })
    expect((await filesApi.folder(slips, byName, null)).total).toBe(6)
  })

  it('lets only the owner or the super administrator remove', async () => {
    await as('admin', 'files-viewer')
    const top = await filesApi.folder('fr_ming', byName, null)
    const error = await failure(filesApi.remove([top.items[0]?.id ?? '']))
    expect(error.code).toBe('files.remove_forbidden')
  })

  it('empties the trash and counts the rows', async () => {
    await as('super-admin')
    expect(await filesApi.empty()).toEqual({ purged: 3 })
    expect((await filesApi.locations()).trash.count).toBe(0)
  })

  it('lists what left iCloud, a folder that left with its content as one row', async () => {
    await as('super-admin')
    const left = await filesApi.left([], null)
    expect(left.items.map((i) => i.name)).toEqual([
      'Old car insurance',
      'Screen recording 2026-10-02.mov',
      'IMG_2231 copy.jpg',
      'Meeting notes draft.txt',
      'Installer backup.zip',
    ])
    expect(left.items[0]?.nested).toBe(6)
  })

  it('counts the files only in the vault and the trash in the vault summary', async () => {
    await as('super-admin')
    const summary = await apiRequest<VaultSummary>('GET', '/vault/summary')
    expect(summary.files.trashCount).toBe(3)
    expect(summary.files.onlyInVaultCount).toBeGreaterThan(0)
  })
})

describe('search', () => {
  it('matches the start of words of the name or of the folders above', async () => {
    await as('super-admin')
    const found = await filesApi.search('tax', [], null, 50)
    expect(found.items.map((i) => i.name)).toContain('2024 income tax return.pdf')
    expect(found.items.map((i) => i.name)).toContain('Notes.txt')
    const none = await filesApi.search('tax', [], null, 50)
    expect(none.total).toBe(found.total)
    await as('admin')
    expect((await filesApi.search('tax', [], null, 50)).total).toBe(0)
  })
})

describe('the files settings', () => {
  it('turns the backup on: the first listing waits, a sync starts', async () => {
    await as('super-admin')
    const before = await filesApi.settings('a_dad')
    expect(before.enabled).toBe(false)
    // The account folder's files/: nothing to choose.
    expect(before).toMatchObject({ defaultFolder: '/icloud-2/dad/files', folderFixed: true })
    // Managed, not seen: the totals without the folders' names.
    const estimate = await filesApi.estimate('a_dad')
    expect(estimate).toMatchObject({ foldersHidden: true, folders: [] })
    expect(estimate.total.items).toBeGreaterThan(0)
    const after = await filesApi.updateSettings('a_dad', {
      enabled: true,
      selection: { folders: null, newFolders: true, exclude: [], maxFileBytes: null },
      startSync: true,
    })
    expect(after).toMatchObject({
      enabled: true,
      state: 'first_sync',
      folder: '/icloud-2/dad/files',
    })
    const changed = await failure(
      filesApi.updateSettings('a_dad', { enabled: true, folder: '/icloud-2/elsewhere' }),
    )
    expect(changed.field('folder')?.code).toBe('files.folder_fixed')
  })

  it('refuses a folder that overlaps another backup (the older layout)', async () => {
    await as('super-admin', 'folders-older')
    const before = await filesApi.settings('a_dad')
    expect(before).toMatchObject({ defaultFolder: '/icloud-2/dad-files', folderFixed: false })
    const error = await failure(
      filesApi.updateSettings('a_dad', { enabled: true, folder: '/icloud/ming' }),
    )
    expect(error.field('folder')?.code).toBe('backup.in_use')
    const after = await filesApi.updateSettings('a_dad', { enabled: true })
    expect(after.folder).toBe('/icloud-2/dad-files')
  })

  it('says why the estimate cannot be made', async () => {
    await as('super-admin', 'files-adp')
    expect((await failure(filesApi.estimate('a_ming'))).code).toBe('files.unavailable')
    await as('super-admin', 'files-estimate-busy')
    const busy = await failure(filesApi.estimate('a_dad'))
    expect([busy.status, busy.code]).toEqual([503, 'files.icloud_busy'])
  })

  it('names no folders to an administrator who does not see the files', async () => {
    await as('admin')
    const estimate = await filesApi.estimate('a_ming')
    expect(estimate.foldersHidden).toBe(true)
    expect(estimate.folders).toEqual([])
    expect(estimate.total.bytes).toBeGreaterThan(0)
    const refused = await failure(
      filesApi.updateSettings('a_ming', {
        enabled: true,
        selection: { folders: ['Scans'], newFolders: true, exclude: [], maxFileBytes: null },
      }),
    )
    expect(refused.status).toBe(403)
  })

  it('decides on files mirror mode held', async () => {
    await as('super-admin', 'files-held')
    expect((await filesApi.settings('a_ming')).held?.count).toBe(128)
    expect((await filesApi.held('a_ming', 'keep')).held).toBeNull()
    expect((await failure(filesApi.held('a_ming', 'keep'))).code).toBe('account.nothing_held')
  })

  it('gives a viewer the files on their own, and records it', async () => {
    await as('super-admin')
    const detail = await accountsApi.addViewer('a_ming', 'u_meiling', true)
    expect(detail.fileViewers).toEqual(['u_meiling'])
    // A new viewer without a body sees the photos only.
    const hua = await accountsApi.addViewer('a_ming', 'u_hua')
    expect(hua.fileViewers).toEqual(['u_meiling'])
  })
})
