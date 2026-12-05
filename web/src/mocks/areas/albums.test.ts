import { describe, expect, it } from 'vitest'

import { api, apiRequest } from '@/api/client'
import { ApiError } from '@/api/errors'
import type {
  AlbumList,
  AlbumSummary,
  AssetPage,
  BucketList,
  LibraryCounts,
  ListFacets,
  PeopleList,
  Person,
  SearchOptions,
  SearchSuggestions,
} from '@/api/types'
import { libraryState } from '@/mocks/areas/library'
import { albumsOf } from '@/mocks/library/item-albums'
import { annotationsOf, metadataOf } from '@/mocks/library/metadata'
import { facesOf } from '@/mocks/library/people'
import { setupMockApi } from '@/test/server'

import { itemById } from './library'

const mock = setupMockApi()

async function as(scenario: 'user' | 'admin' | 'super-admin', ...tweaks: string[]) {
  mock.reset(scenario, ...tweaks)
  await api.session.get()
}

const get = <T>(path: string) => apiRequest<T>('GET', path)

async function failure(promise: Promise<unknown>): Promise<ApiError> {
  try {
    await promise
  } catch (error) {
    if (error instanceof ApiError) return error
    throw error
  }
  throw new Error('expected a refusal')
}

/** Every item of a list, page by page. */
async function everything(query: string): Promise<AssetPage['items']> {
  const out: AssetPage['items'] = []
  let cursor: string | null = null
  do {
    const page: AssetPage = await get<AssetPage>(
      `/library/assets?${query}&limit=500${cursor ? `&after=${encodeURIComponent(cursor)}` : ''}`,
    )
    out.push(...page.items)
    cursor = page.next
  } while (cursor)
  return out
}

function byName(list: AlbumList, name: string): AlbumSummary {
  const found = list.albums.find((a) => a.name === name)
  if (!found) throw new Error(`no album ${name}`)
  return found
}

function item(id: string) {
  const found = itemById(mock.db, libraryState(mock.db), id)
  if (!found) throw new Error(`no item ${id}`)
  return found
}

describe('the album list', () => {
  it("lists the albums and folders of the accounts the user sees in iCloud's order, a folder in a folder", async () => {
    await as('super-admin')
    const list = await get<AlbumList>('/albums')
    const accounts = new Set(list.albums.map((a) => a.accountId))
    // The super administrator too: own and shared accounts, not Dad's.
    expect(accounts).toEqual(new Set(['a_ming', 'a_meiling', 'a_hua', 'a_ming_old']))
    const trips = byName(list, 'Trips')
    expect(trips.kind).toBe('folder')
    expect(trips.parentId).toBeNull()
    const earlier = byName(list, 'Earlier trips')
    expect(earlier.parentId).toBe(trips.id)
    expect(byName(list, 'Paris 2019').parentId).toBe(earlier.id)
    // Siblings in iCloud's order.
    const top = list.albums.filter((a) => a.accountId === 'a_ming' && a.parentId === null)
    expect(top.map((a) => a.position)).toEqual(top.map((_, i) => i + 1))
    // Albums have a cover and their days; folders have neither.
    const japan = byName(list, 'Japan 2024')
    expect(japan.count).toBeGreaterThan(10)
    expect(japan.covers).toHaveLength(1)
    expect(japan.firstDay?.startsWith('2024-')).toBe(true)
    expect(trips.covers).toEqual([])
  })

  it('keeps the album deleted in iCloud, with only what the vault still holds', async () => {
    await as('super-admin')
    const kenting = byName(await get<AlbumList>('/albums'), 'Kenting 2021')
    expect(kenting.count).toBeGreaterThan(5)
    const items = await everything(`album=${kenting.id}`)
    expect(items).toHaveLength(kenting.count)
    expect(items.every((i) => !i.inIcloud)).toBe(true)
  })

  it('keeps photos that left iCloud in their albums, looking like the rest', async () => {
    await as('super-admin')
    const list = await get<AlbumList>('/albums?accounts=a_ming,a_meiling')
    let mixed = 0
    for (const album of list.albums.filter((a) => a.kind === 'album' && a.count > 0)) {
      const items = await everything(`album=${album.id}`)
      if (items.some((i) => !i.inIcloud) && items.some((i) => i.inIcloud)) mixed += 1
    }
    expect(mixed).toBeGreaterThan(1)
  })

  it('shows the shared library to those who see its account', async () => {
    await as('super-admin')
    const [shared] = (await get<AlbumList>('/albums')).sharedLibraries
    expect(shared?.accountIds).toEqual(['a_ming'])
    expect(shared?.covers).toHaveLength(5)
    const total = (await get<BucketList>(`/library/buckets?library=${shared?.id}&granularity=none`))
      .total
    expect(total).toBe(shared?.count)
    await as('user')
    expect((await get<AlbumList>('/albums')).sharedLibraries).toEqual([])
    expect((await failure(get(`/library/assets?library=${shared?.id}`))).status).toBe(404)
  })

  it('narrows to the accounts asked for, never past those the user sees', async () => {
    await as('admin')
    const all = await get<AlbumList>('/albums')
    expect(new Set(all.albums.map((a) => a.accountId))).toEqual(new Set(['a_ming', 'a_meiling']))
    const mine = await get<AlbumList>('/albums?accounts=a_meiling,a_hua')
    expect(new Set(mine.albums.map((a) => a.accountId))).toEqual(new Set(['a_meiling']))
  })

  it('has nothing when no album was made in iCloud', async () => {
    await as('user', 'no-albums')
    expect((await get<AlbumList>('/albums')).albums).toEqual([])
  })
})

describe("an album's items", () => {
  it("lists in the album's order, one bucket, paging both ways and around an item", async () => {
    await as('super-admin')
    const japan = byName(await get<AlbumList>('/albums'), 'Japan 2024')
    const buckets = await get<BucketList>(`/library/buckets?album=${japan.id}&granularity=none`)
    expect(buckets.buckets).toHaveLength(1)
    expect(buckets.total).toBe(japan.count)
    const items = await everything(`album=${japan.id}`)
    expect(items).toHaveLength(japan.count)
    // Oldest first here: not the timeline's order.
    const times = items.map((i) => i.localTime)
    expect([...times].sort()).toEqual(times)
    expect(items.every((i) => metadataOf(item(i.id)).place?.name.match(/Tokyo|Kyoto/))).toBe(true)
    const middle = items[Math.floor(items.length / 2)]
    const around = await get<AssetPage>(
      `/library/assets?album=${japan.id}&around=${encodeURIComponent(middle?.id ?? '')}&limit=9`,
    )
    expect(around.items.map((i) => i.id)).toContain(middle?.id)
    const index = items.findIndex((i) => i.id === around.items[0]?.id)
    expect(around.items.map((i) => i.id)).toEqual(items.slice(index, index + 9).map((i) => i.id))
    const before = await get<AssetPage>(
      `/library/assets?album=${japan.id}&before=${encodeURIComponent(around.prev ?? '')}&limit=3`,
    )
    expect(before.items.map((i) => i.id)).toEqual(items.slice(index - 3, index).map((i) => i.id))
  })

  it('puts the cover first unless iCloud chose another, and leaves out hidden and trashed items', async () => {
    await as('super-admin')
    const list = await get<AlbumList>('/albums')
    const family = byName(list, 'Family')
    const items = await everything(`album=${family.id}`)
    expect(items.every((i) => i.area === 'library')).toBe(true)
    // Family's cover is the photo iCloud chose, not its first.
    expect(items.map((i) => i.id)).toContain(family.covers[0]?.id)
    expect(family.covers[0]?.id).not.toBe(items[0]?.id)
    const dunes = byName(list, 'Dunes')
    expect(dunes.covers[0]?.id).toBe((await everything(`album=${dunes.id}`))[0]?.id)
  })

  it('in capture order when asked, as a search filter', async () => {
    await as('super-admin')
    const japan = byName(await get<AlbumList>('/albums'), 'Japan 2024')
    const items = await everything(`album=${japan.id}&order=taken`)
    const times = items.map((i) => i.localTime)
    expect([...times].sort().reverse()).toEqual(times)
  })

  it("answers 404 for another account's album, as for one that does not exist", async () => {
    await as('super-admin')
    const japan = byName(await get<AlbumList>('/albums'), 'Japan 2024')
    await as('user')
    for (const path of [
      `/albums/${japan.id}`,
      `/library/assets?album=${japan.id}`,
      `/library/buckets?album=${japan.id}&granularity=none`,
      '/albums/al_nothing',
    ]) {
      const error = await failure(get(path))
      expect(error.status).toBe(404)
      expect(error.code).toBe('not_found')
    }
  })

  it('tells the viewer which albums an item is in', async () => {
    await as('super-admin')
    const japan = byName(await get<AlbumList>('/albums'), 'Japan 2024')
    const [first] = await everything(`album=${japan.id}`)
    // As the viewer's detail has them: the folders above, and the album's cover.
    expect(albumsOf(mock.db, item(first?.id ?? ''))).toContainEqual({
      id: japan.id,
      name: 'Japan 2024',
      folders: ['Trips'],
      cover: japan.covers[0]?.thumb ?? null,
    })
    const paris = byName(await get<AlbumList>('/albums'), 'Paris 2019')
    const [there] = await everything(`album=${paris.id}`)
    expect(albumsOf(mock.db, item(there?.id ?? '')).map((a) => a.folders)).toContainEqual([
      'Trips',
      'Earlier trips',
    ])
  })
})

describe('the timeline still lists without this area', () => {
  it('passes plain list requests on to the library', async () => {
    await as('user')
    const page = await get<AssetPage>('/library/assets?limit=20')
    expect(page.items).toHaveLength(20)
    const times = page.items.map((i) => i.localTime)
    expect([...times].sort().reverse()).toEqual(times)
  })
})

describe('counts', () => {
  it('counts smart albums and areas as their lists do', async () => {
    await as('super-admin')
    const counts = await get<LibraryCounts>('/library/counts?accounts=a_hua')
    const total = async (q: string) =>
      (await get<BucketList>(`/library/buckets?accounts=a_hua&granularity=none&${q}`)).total
    expect(counts.smart.videos).toBe(await total('kind=video'))
    expect(counts.smart.favorites).toBe(await total('favorite=true'))
    expect(counts.smart.live_photos).toBe(await total('flag=live'))
    expect(counts.smart.bursts).toBe(await total('flag=burst'))
    expect(counts.library).toBe(await total(''))
    expect(counts.hidden).toBeNull()
  })
})

describe('search', () => {
  it('finds every word as the start of a place, keyword, title, file name, album or label', async () => {
    await as('super-admin')
    const items = await everything('q=kyoto&accounts=a_ming')
    expect(items.length).toBeGreaterThan(10)
    for (const found of items.slice(0, 50)) {
      const meta = metadataOf(item(found.id))
      const inAlbum = albumsOf(mock.db, item(found.id)).some((a) => /kyoto/i.test(a.name ?? ''))
      expect(/kyoto/i.test(meta.place?.name ?? '') || inAlbum).toBe(true)
    }
    const labelled = await everything('q=coa&accounts=a_meiling&from=2026-01-01')
    expect(labelled.length).toBeGreaterThan(0)
    for (const found of labelled) {
      const labels = annotationsOf(item(found.id)).flatMap((a) => [
        ...(a.body.labels ?? []),
        ...(a.body.objects ?? []).map((o) => o.label),
      ])
      expect(labels).toContain('coast')
    }
    const named = await everything('q=img+1234&accounts=a_ming')
    expect(named.every((f) => metadataOf(item(f.id)).fileName.startsWith('IMG_1234'))).toBe(true)
  })

  it('filters by camera, place, location, storage, source and media types', async () => {
    await as('admin')
    const camera = await everything('camera=eos%20r6')
    expect(camera.length).toBeGreaterThan(0)
    expect(camera.every((f) => metadataOf(item(f.id)).camera?.model === 'EOS R6')).toBe(true)
    const place = await everything('place=taipei&inIcloud=false&from=2025-01-01')
    expect(place.length).toBeGreaterThan(0)
    expect(
      place.every((f) => !f.inIcloud && /taipei/i.test(metadataOf(item(f.id)).place?.name ?? '')),
    ).toBe(true)
    // A place by its Chinese name, written with either Tai: Xinyi District, Taipei City.
    const xinyi = await everything('place=xinyi&from=2025-01-01')
    expect(xinyi.length).toBeGreaterThan(0)
    for (const name of [
      '\u4fe1\u7fa9',
      '\u81fa\u5317\u5e02\u4fe1\u7fa9\u5340',
      '\u53f0\u5317\u5e02\u4fe1\u7fa9\u5340',
    ]) {
      const chinese = await everything(`place=${encodeURIComponent(name)}&from=2025-01-01`)
      expect(chinese.map((f) => f.id)).toEqual(xinyi.map((f) => f.id))
    }
    const nowhere = await everything('hasLocation=false&from=2026-06-01')
    expect(nowhere.every((f) => metadataOf(item(f.id)).place === null)).toBe(true)
    const tagged = await everything('annotationSource=scene-tags&from=2026-09-01')
    expect(tagged.length).toBeGreaterThan(0)
    expect(tagged.every((f) => annotationsOf(item(f.id)).length > 0)).toBe(true)
    const media = await everything('media=video,screenshot&from=2026-01-01')
    expect(media.every((f) => f.kind === 'video' || f.flags.includes('screenshot'))).toBe(true)
  })

  it('counts media types over the list without its own media filter', async () => {
    await as('user')
    const facets = await get<ListFacets>('/library/facets?q=taipei&media=video')
    const all = await everything('q=taipei')
    expect(facets.total).toBe(all.length)
    expect(facets.media.video).toBe(all.filter((i) => i.kind === 'video').length)
    expect(facets.media.photo + facets.media.video).toBe(all.length)
    const plain = await get<ListFacets>('/library/facets?favorite=true')
    const favourites = await get<BucketList>('/library/buckets?favorite=true&granularity=none')
    expect(plain.total).toBe(favourites.total)
  })

  it('opens the viewer around a result', async () => {
    await as('user')
    const all = await everything('q=taipei')
    const middle = all[20]
    const around = await get<AssetPage>(
      `/library/assets?q=taipei&around=${encodeURIComponent(middle?.id ?? '')}&limit=5`,
    )
    expect(around.items.map((i) => i.id)).toEqual(all.slice(18, 23).map((i) => i.id))
  })

  it('suggests albums, keywords, places, cameras and labels the user can see', async () => {
    await as('super-admin')
    const ming = await get<SearchSuggestions>('/search/suggestions?q=ja')
    expect(ming.albums.map((a) => a.name)).toContain('Japan 2024')
    const cat = await get<SearchSuggestions>('/search/suggestions?q=ca')
    expect(cat.keywords.map((k) => k.text)).toContain('cat')
    const eos = await get<SearchSuggestions>('/search/suggestions?q=eos')
    expect(eos.cameras.map((c) => c.model)).toEqual(['EOS R6'])
    const taipei = await get<SearchSuggestions>('/search/suggestions?q=taipei')
    expect(taipei.places.length).toBeGreaterThan(1)
    // In Chinese too, with either Tai: Taipei City's places, not New Taipei City's.
    for (const typed of ['\u53f0\u5317', '\u81fa\u5317']) {
      const chinese = await get<SearchSuggestions>(
        `/search/suggestions?q=${encodeURIComponent(typed)}`,
      )
      expect(chinese.places.map((p) => p.name)).toEqual(
        taipei.places.map((p) => p.name).filter((n) => !n.includes('New Taipei')),
      )
      expect(
        chinese.places.every((p) => p.placeName.short.zhHant.startsWith('\u81fa\u5317\u5e02')),
      ).toBe(true)
    }
    const coast = await get<SearchSuggestions>('/search/suggestions?q=coa')
    expect(coast.labels[0]).toMatchObject({ name: 'coast', source: { namespace: 'scene-tags' } })
    expect(coast.labels[0]?.count).toBeGreaterThan(0)
    // Hua sees only her account: no album, label or count from the others.
    await as('user')
    const hua = await get<SearchSuggestions>('/search/suggestions?q=ja')
    expect(hua.albums).toEqual([])
    expect((await get<SearchSuggestions>('/search/suggestions?q=coa')).labels).toEqual([])
    const options = await get<SearchOptions>('/search/options')
    expect(options.sources).toEqual([])
    const cameras = options.cameras.reduce((sum, c) => sum + c.count, 0)
    const hers = await get<BucketList>('/library/buckets?granularity=none')
    expect(cameras).toBeLessThanOrEqual(hers.total)
  })
})

describe('people, from iCloud', () => {
  it("lists each account's named people with how many photos show them, and filters by one", async () => {
    await as('user')
    const { people } = await get<PeopleList>('/people')
    expect(people.length).toBe(3)
    expect(people.every((p) => p.accountId === 'a_hua' && p.count > 0 && p.avatar)).toBe(true)
    const [first] = people
    if (!first) throw new Error('a person')
    expect(await get<Person>(`/people/${encodeURIComponent(first.id)}`)).toEqual(first)
    // The filter lists the photos showing them, as many as counted.
    const shown = await everything(`person=${encodeURIComponent(first.id)}`)
    expect(shown.length).toBe(first.count)
    for (const s of shown.slice(0, 5)) {
      expect(facesOf(item(s.id), false).some((f) => f.person.id === first.id)).toBe(true)
    }
    // Searching the name finds the same photos (and the suggestion offers them).
    const word = first.name.split(' ')[0] ?? first.name
    const found = await everything(`q=${encodeURIComponent(word)}`)
    expect(found.map((f) => f.id)).toEqual(expect.arrayContaining(shown.map((s) => s.id)))
    const suggested = await get<SearchSuggestions>(
      `/search/suggestions?q=${encodeURIComponent(word)}`,
    )
    expect(suggested.people?.map((p) => p.id)).toContain(first.id)
    // The viewer names them, with their faces where a box fits.
    const detail = await get<{ people: { id: string; name: string }[] }>(
      `/assets/${encodeURIComponent(shown[0]?.id ?? '')}`,
    )
    expect(detail.people.map((p) => p.id)).toContain(first.id)
  })

  it('keeps people to those who see their account', async () => {
    await as('super-admin')
    const all = (await get<PeopleList>('/people')).people
    const ming = all.find((p) => p.accountId === 'a_ming')
    if (!ming) throw new Error("someone in Ming's photos")
    await as('user')
    expect((await get<PeopleList>('/people')).people.some((p) => p.accountId === 'a_ming')).toBe(
      false,
    )
    expect((await failure(get(`/people/${encodeURIComponent(ming.id)}`))).status).toBe(404)
    expect((await failure(get(`/people/${encodeURIComponent(ming.id)}/avatar`))).status).toBe(404)
    expect(await everything(`person=${encodeURIComponent(ming.id)}`)).toEqual([])
    const s = await get<SearchSuggestions>(`/search/suggestions?q=${encodeURIComponent(ming.name)}`)
    expect(s.people?.some((p) => p.accountId === 'a_ming')).toBe(false)
  })
})
