import createClient from 'openapi-fetch'
import { ApiError } from './error'
import type { components, paths } from './schema'

export type Action = components['schemas']['Action']
export type Colleague = components['schemas']['Colleague']
export type Entry = components['schemas']['Entry']
export type Mission = components['schemas']['Mission']
export type MissionStatus = components['schemas']['MissionStatus']

/** Checks paths, parameters and answers against the description of the API. */
const client = createClient<paths>({
  baseUrl: `${window.location.origin}/api`,
  // Looked up at each call, for tests to replace it.
  fetch: (request) => fetch(request),
})

async function unwrap<T>(
  call: Promise<{ data?: T; error?: unknown; response: Response }>,
): Promise<T> {
  const { data, error, response } = await call
  if (!response.ok || data === undefined) throw ApiError.from(response.status, error)
  return data
}

export const api = {
  colleagues: () => unwrap(client.GET('/v1/colleagues')),
  createColleague: (name: string) => unwrap(client.POST('/v1/colleagues', { body: { name } })),
  missions: () => unwrap(client.GET('/v1/missions')),
  mission: (id: string) => unwrap(client.GET('/v1/missions/{id}', { params: { path: { id } } })),
  createMission: (colleague_id: string, objective: string) =>
    unwrap(client.POST('/v1/missions', { body: { colleague_id, objective } })),
  act: (id: string, action: Action) =>
    unwrap(client.POST('/v1/missions/{id}/actions', { params: { path: { id } }, body: action })),
  journal: (id: string, from: number, limit: number) =>
    unwrap(
      client.GET('/v1/missions/{id}/journal', {
        params: { path: { id }, query: { from, limit } },
      }),
    ),
}
