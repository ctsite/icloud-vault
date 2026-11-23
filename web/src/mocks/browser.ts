import { network } from 'virtual:msw'

export async function startBrowserMock(): Promise<void> {
  network.configure({ handlers: [] })
  await network.enable()
}
