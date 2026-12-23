import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { ApiError } from './error'

export const SESSION = ['session']

async function request(method: string, body?: unknown): Promise<Response> {
  const response = await fetch('/session', {
    method,
    headers: { 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  })
  if (response.ok) return response
  throw ApiError.from(response.status, await response.json().catch(() => null))
}

/** Whether a session is open. */
export function useSession() {
  return useQuery({
    queryKey: SESSION,
    staleTime: Infinity,
    queryFn: async () => {
      try {
        await request('GET')
        return true
      } catch (error) {
        if (error instanceof ApiError && error.status === 401) return false
        throw error
      }
    },
  })
}

export function useLogIn() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: (password: string) => request('POST', { password }),
    onSuccess: () => queryClient.setQueryData(SESSION, true),
  })
}

export function useLogOut() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: () => request('DELETE'),
    onSuccess: () => {
      // Nothing must remain for the next person.
      queryClient.removeQueries({ predicate: ({ queryKey }) => queryKey[0] !== SESSION[0] })
      queryClient.setQueryData(SESSION, false)
    },
  })
}
