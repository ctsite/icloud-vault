/** API tokens and webhooks: calls and queries (docs/api/integrations.md). */
import {
  useInfiniteQuery,
  useMutation,
  useQuery,
  useQueryClient,
  type QueryClient,
} from '@tanstack/react-query'

import { auditKeys } from './audit'
import { apiRequest, type RequestOptions } from './client'
import type {
  ApiTokenList,
  CreatedToken,
  CreatedWebhook,
  Delivery,
  DeliveryList,
  NewTokenRequest,
  NewWebhookRequest,
  Webhook,
  WebhookList,
  WebhookUpdate,
} from './types'

export const integrationKeys = {
  tokens: ['tokens'] as const,
  webhooks: ['webhooks'] as const,
  deliveries: (id: string) => ['webhooks', 'deliveries', id] as const,
}

const hook = (id: string) => `/webhooks/${encodeURIComponent(id)}`

export const integrationsApi = {
  tokens: (options?: RequestOptions) =>
    apiRequest<ApiTokenList>('GET', '/tokens', undefined, options),
  createToken: (body: NewTokenRequest) => apiRequest<CreatedToken>('POST', '/tokens', body),
  revokeToken: (id: string) => apiRequest<undefined>('DELETE', `/tokens/${encodeURIComponent(id)}`),
  webhooks: (options?: RequestOptions) =>
    apiRequest<WebhookList>('GET', '/webhooks', undefined, options),
  createWebhook: (body: NewWebhookRequest) => apiRequest<CreatedWebhook>('POST', '/webhooks', body),
  updateWebhook: (id: string, body: WebhookUpdate) => apiRequest<Webhook>('PATCH', hook(id), body),
  deleteWebhook: (id: string) => apiRequest<undefined>('DELETE', hook(id)),
  test: (id: string) => apiRequest<Delivery>('POST', `${hook(id)}/test`),
  deliveries: (id: string, before: string | null, options?: RequestOptions) =>
    apiRequest<DeliveryList>(
      'GET',
      `${hook(id)}/deliveries${before ? `?before=${encodeURIComponent(before)}` : ''}`,
      undefined,
      options,
    ),
  resend: (id: string, deliveryId: string) =>
    apiRequest<Delivery>('POST', `${hook(id)}/deliveries/${encodeURIComponent(deliveryId)}/resend`),
}

function changed(client: QueryClient) {
  void client.invalidateQueries({ queryKey: integrationKeys.tokens })
  void client.invalidateQueries({ queryKey: integrationKeys.webhooks })
  void client.invalidateQueries({ queryKey: auditKeys.all })
}

export function useTokens() {
  return useQuery({
    queryKey: integrationKeys.tokens,
    queryFn: ({ signal }) => integrationsApi.tokens({ signal }),
  })
}

export function useCreateToken() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: NewTokenRequest) => integrationsApi.createToken(body),
    onSuccess: () => changed(client),
  })
}

export function useRevokeToken() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => integrationsApi.revokeToken(id),
    onSuccess: () => changed(client),
  })
}

export function useWebhooks() {
  return useQuery({
    queryKey: integrationKeys.webhooks,
    queryFn: ({ signal }) => integrationsApi.webhooks({ signal }),
  })
}

export function useCreateWebhook() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: NewWebhookRequest) => integrationsApi.createWebhook(body),
    onSuccess: () => changed(client),
  })
}

export function useUpdateWebhook(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (body: WebhookUpdate) => integrationsApi.updateWebhook(id, body),
    onSuccess: () => changed(client),
  })
}

export function useDeleteWebhook() {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (id: string) => integrationsApi.deleteWebhook(id),
    onSuccess: () => changed(client),
  })
}

/** Whether a delivery is still on its way (not yet tried, or being tried). */
export function isUnsettled(delivery: Delivery): boolean {
  return (
    delivery.state === 'delivering' || (delivery.state === 'pending' && delivery.attempts === 0)
  )
}

/**
 * A webhook's delivery log, newest first. While a delivery is on its way the
 * log reloads every second, so a test event's result shows by itself.
 */
export function useDeliveries(id: string) {
  return useInfiniteQuery({
    queryKey: integrationKeys.deliveries(id),
    queryFn: ({ pageParam, signal }) => integrationsApi.deliveries(id, pageParam, { signal }),
    initialPageParam: null as string | null,
    getNextPageParam: (page) => page.next,
    refetchInterval: (query) =>
      query.state.data?.pages.some((page) => page.items.some(isUnsettled)) ? 1000 : false,
  })
}

/** Sends a test event, or a delivery again; the log and the webhook's status reload. */
export function useSendDelivery(id: string) {
  const client = useQueryClient()
  return useMutation({
    mutationFn: (deliveryId: string | null) =>
      deliveryId ? integrationsApi.resend(id, deliveryId) : integrationsApi.test(id),
    onSuccess: () => {
      void client.invalidateQueries({ queryKey: integrationKeys.deliveries(id) })
      void client.invalidateQueries({ queryKey: integrationKeys.webhooks })
    },
  })
}
