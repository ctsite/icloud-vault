import { act, render, screen, waitFor } from '@testing-library/react'
import { useEffect } from 'react'
import { MemoryRouter, Route, Routes, useNavigate } from 'react-router'
import { afterEach, describe, expect, it, vi } from 'vitest'

import { useRouteFocus } from './route-focus'

const navigation: { go: (path: string) => void } = { go: () => undefined }

function Shell({ children }: { children: React.ReactNode }) {
  useRouteFocus()
  const navigate = useNavigate()
  useEffect(() => {
    navigation.go = (path) => void navigate(path)
  }, [navigate])
  return <main id="main">{children}</main>
}

function Page({ title }: { title: string }) {
  return (
    <>
      <h1>{title}</h1>
      <button type="button">{`Act on ${title}`}</button>
    </>
  )
}

function renderApp() {
  return render(
    <MemoryRouter initialEntries={['/a']}>
      <Routes>
        <Route
          path="/a"
          element={
            <Shell>
              <Page title="A" />
            </Shell>
          }
        />
        <Route
          path="/b"
          element={
            <Shell>
              <Page title="B" />
            </Shell>
          }
        />
      </Routes>
    </MemoryRouter>,
  )
}

describe('focus after a navigation', () => {
  afterEach(() => vi.restoreAllMocks())

  it("moves to the new page's heading, and the page starts at the top", async () => {
    const scrollTo = vi.spyOn(window, 'scrollTo').mockImplementation(() => undefined)
    renderApp()
    act(() => navigation.go('/b'))
    await waitFor(() => expect(screen.getByRole('heading', { name: 'B' })).toHaveFocus())
    expect(scrollTo).toHaveBeenCalledWith({ top: 0 })
  })

  it('leaves focus that was put in the page on purpose, and still starts at the top', async () => {
    const scrollTo = vi.spyOn(window, 'scrollTo').mockImplementation(() => undefined)
    renderApp()
    act(() => navigation.go('/b'))
    // Before the next frame: a dialog giving focus back, say.
    screen.getByRole('button', { name: 'Act on B' }).focus()
    await waitFor(() => expect(scrollTo).toHaveBeenCalledWith({ top: 0 }))
    expect(screen.getByRole('button', { name: 'Act on B' })).toHaveFocus()
  })
})
