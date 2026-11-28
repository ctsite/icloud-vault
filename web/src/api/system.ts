/**
 * System settings: calls and queries (docs/api/system.md). Instance settings
 * and network follow the server; roots, channels, the certificate file
 * chooser and the security summary are additions.
 */
import { useMutation, useQuery, useQueryClient, type QueryClient } from '@tanstack/react-query'

import { apiRequest, type RequestOptions } from './client'
import { queryKeys } from './queries'
import type {
  BackupRoot,
  BackupRootList,
  CertificateCheck,
  CertificateInfo,
  ChannelConfig,
  ChannelConfigList,
  ChannelDeliveryList,
  ChannelInput,
  ChannelTestResult,
  FileListing,
  InstanceInfo,
  InstanceSettings,
  InstanceSettingsUpdate,
  NetworkSettings,
  NetworkView,
  PackageNetwork,
  PortChange,
  PortCheck,
  SecuritySummary,
} from './types'

export const systemKeys = {
  instance: ['instance'] as const,
  settings: ['settings'] as const,
  network: ['settings', 'network'] as const,
  package: ['settings', 'network', 'package'] as const,
  portCheck: (http: number, https: number) =>
    ['settings', 'network', 'ports', 'check', http, https] as const,
  portChange: (id: string) => ['settings', 'network', 'ports', id] as const,
  files: (path: string | null) => ['settings', 'network', 'files', path ?? ''] as const,
  roots: ['settings', 'roots'] as const,
  channels: ['settings', 'channels'] as const,
  security: ['settings', 'security'] as const,
}

const channelPath = (id: string) => `/settings/notification-channels/${encodeURIComponent(id)}`

export const systemApi = {
  instance: (options?: RequestOptions) =>
    apiRequest<InstanceInfo>('GET', '/instance', undefined, options),
  settings: (options?: RequestOptions) =>
    apiRequest<InstanceSettings>('GET', '/settings', undefined, options),
  updateSettings: (body: InstanceSettingsUpdate) =>
    apiRequest<InstanceSettings>('PATCH', '/settings', body),
  network: (options?: RequestOptions) =>
    apiRequest<NetworkView>('GET', '/settings/network', undefined, options),
  /** Replaces every network setting: send the whole object. */
  applyNetwork: (body: NetworkSettings) =>
    apiRequest<NetworkView>('PUT', '/settings/network', body),
  validateCertificate: (body: CertificateCheck) =>
    apiRequest<CertificateInfo>('POST', '/settings/network/validate', body),
  /** Addition: what the QNAP package's manager says (it is asked with a short timeout). */
  packageNetwork: (options?: RequestOptions) =>
    apiRequest<PackageNetwork>('GET', '/settings/network/package', undefined, options),
  checkPorts: (body: { httpPort: number; httpsPort: number }, options?: RequestOptions) =>
    apiRequest<PortCheck>('POST', '/settings/network/ports/check', body, options),
  changePorts: (body: { httpPort: number; httpsPort: number }) =>
    apiRequest<PortChange>('POST', '/settings/network/ports', body),
  portChange: (id: string, options?: RequestOptions) =>
    apiRequest<PortChange>(
      'GET',
      `/settings/network/ports/${encodeURIComponent(id)}`,
      undefined,
      options,
    ),
  files: (path: string | null, options?: RequestOptions) =>
    apiRequest<FileListing>(
      'GET',
      `/settings/network/files${path ? `?path=${encodeURIComponent(path)}` : ''}`,
      undefined,
      options,
    ),
  roots: (options?: RequestOptions) =>
    apiRequest<BackupRootList>('GET', '/settings/roots', undefined, options),
  addRoot: (path: string) => apiRequest<BackupRoot>('POST', '/settings/roots', { path }),
  removeRoot: (path: string) =>
    apiRequest<undefined>('DELETE', `/settings/roots?path=${encodeURIComponent(path)}`),
  channels: (options?: RequestOptions) =>
    apiRequest<ChannelConfigList>('GET', '/settings/notification-channels', undefined, options),
  addChannel: (body: ChannelInput) =>
    apiRequest<ChannelConfig>('POST', '/settings/notification-channels', body),
  updateChannel: (id: string, body: Partial<ChannelInput>) =>
    apiRequest<ChannelConfig>('PATCH', channelPath(id), body),
  removeChannel: (id: string) => apiRequest<undefined>('DELETE', channelPath(id)),
  testChannel: (id: string) => apiRequest<ChannelTestResult>('POST', `${channelPath(id)}/test`),
  channelDeliveries: (id: string, options?: RequestOptions) =>
    apiRequest<ChannelDeliveryList>('GET', `${channelPath(id)}/deliveries`, undefined, options),
  security: (options?: RequestOptions) =>
    apiRequest<SecuritySummary>('GET', '/settings/security', undefined, options),
}

export function useInstanceInfo() {
  return useQuery({
    queryKey: systemKeys.instance,
    queryFn: ({ signal }) => systemApi.instance({ signal }),
  })
}

export function useInstanceSettings() {
  return useQuery({
    queryKey: systemKeys.settings,
    queryFn: ({ signal }) => systemApi.settings({ signal }),
  })
}

export function useUpdateSettings() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: InstanceSettingsUpdate) => systemApi.updateSettings(body),
    onSuccess: (settings, body) => {
      client.setQueryData(systemKeys.settings, settings)
      void client.invalidateQueries({ queryKey: systemKeys.instance })
      // Requiring two-step verification may restrict this very session.
      if (body.requireTotp !== undefined) {
        void client.invalidateQueries({ queryKey: queryKeys.session })
        void client.invalidateQueries({ queryKey: systemKeys.security })
      }
      // The update channel changes what is offered.
      if (body.updateCheck) {
        void client.invalidateQueries({ queryKey: ['updates'] })
        void client.invalidateQueries({ queryKey: queryKeys.attention })
      }
    },
  })
}

export function useNetwork() {
  return useQuery({
    queryKey: systemKeys.network,
    queryFn: ({ signal }) => systemApi.network({ signal }),
  })
}

/** After the network changed: the badges may have too. */
function networkChanged(client: QueryClient, view: NetworkView) {
  client.setQueryData(systemKeys.network, view)
  void client.invalidateQueries({ queryKey: queryKeys.attention })
}

export function useApplyNetwork() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: NetworkSettings) => systemApi.applyNetwork(body),
    onSuccess: (view) => networkChanged(client, view),
  })
}

/** Addition: the QNAP package's view of the ports, when it installed the service. */
export function usePackageNetwork(enabled: boolean) {
  return useQuery({
    queryKey: systemKeys.package,
    queryFn: ({ signal }) => systemApi.packageNetwork({ signal }),
    enabled,
    staleTime: 0,
  })
}

/** Asks the package whether the ports can be used (nothing changes). */
export function useCheckPorts(ports: { http: number; https: number } | null) {
  return useQuery({
    queryKey: systemKeys.portCheck(ports?.http ?? 0, ports?.https ?? 0),
    queryFn: ({ signal }) =>
      systemApi.checkPorts(
        { httpPort: ports?.http ?? 0, httpsPort: ports?.https ?? 0 },
        { signal },
      ),
    enabled: ports !== null,
    staleTime: 0,
    retry: false,
  })
}

export function useChangePorts() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: { httpPort: number; httpsPort: number }) => systemApi.changePorts(body),
    onSuccess: (change) => client.setQueryData(systemKeys.portChange(change.id), change),
  })
}

/** How often a port change is asked about while it is under way. */
export const portChangePollMs = 2_000

/**
 * A port change while it is under way: asked every two seconds, also while
 * the service is away (the container is being created again); the answers
 * stop once it is final.
 */
export function usePortChange(id: string | null) {
  return useQuery({
    queryKey: systemKeys.portChange(id ?? ''),
    queryFn: ({ signal }) => systemApi.portChange(id ?? '', { signal }),
    enabled: id !== null,
    retry: false,
    staleTime: 0,
    refetchOnWindowFocus: false,
    refetchIntervalInBackground: true,
    refetchInterval: (query) => {
      const state = query.state.data?.state
      if (state && state !== 'starting' && state !== 'moving' && !query.state.error) return false
      return portChangePollMs
    },
  })
}

export function useValidateCertificate() {
  return useMutation({
    mutationFn: (body: CertificateCheck) => systemApi.validateCertificate(body),
  })
}

export function useFiles(path: string | null, enabled: boolean) {
  return useQuery({
    queryKey: systemKeys.files(path),
    queryFn: ({ signal }) => systemApi.files(path, { signal }),
    enabled,
    staleTime: 0,
  })
}

export function useRoots() {
  return useQuery({
    queryKey: systemKeys.roots,
    queryFn: ({ signal }) => systemApi.roots({ signal }),
  })
}

export function useRootChange() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ path, add }: { path: string; add: boolean }) =>
      add ? systemApi.addRoot(path).then(() => undefined) : systemApi.removeRoot(path),
    onSuccess: () => void client.invalidateQueries({ queryKey: systemKeys.roots }),
  })
}

export function useChannelConfigs() {
  return useQuery({
    queryKey: systemKeys.channels,
    queryFn: ({ signal }) => systemApi.channels({ signal }),
  })
}

/** What was sent through a channel lately (while its window is open). */
export function useChannelDeliveries(id: string, enabled: boolean) {
  return useQuery({
    queryKey: [...systemKeys.channels, id, 'deliveries'],
    queryFn: ({ signal }) => systemApi.channelDeliveries(id, { signal }),
    enabled,
  })
}

function channelsChanged(client: QueryClient) {
  void client.invalidateQueries({ queryKey: systemKeys.channels })
  // Me lists the channels too.
  void client.invalidateQueries({ queryKey: queryKeys.channels })
}

export function useSaveChannel() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ id, body }: { id: string | null; body: ChannelInput }) =>
      id ? systemApi.updateChannel(id, body) : systemApi.addChannel(body),
    onSuccess: () => channelsChanged(client),
  })
}

export function useToggleChannel() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: ({ id, enabled }: { id: string; enabled: boolean }) =>
      systemApi.updateChannel(id, { enabled }),
    onSuccess: () => channelsChanged(client),
  })
}

export function useRemoveChannel() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => systemApi.removeChannel(id),
    onSuccess: () => channelsChanged(client),
  })
}

export function useTestChannel() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => systemApi.testChannel(id),
    onSettled: () => void client.invalidateQueries({ queryKey: systemKeys.channels }),
  })
}

export function useSecuritySummary() {
  return useQuery({
    queryKey: systemKeys.security,
    queryFn: ({ signal }) => systemApi.security({ signal }),
  })
}
