import { MutationCache, QueryCache, QueryClient } from '@tanstack/react-query'
import { ApiError } from './error'
import { SESSION } from './session'

export function createQueryClient(): QueryClient {
  // The session may end at any time: go back to the login page.
  const onError = (error: unknown) => {
    if (error instanceof ApiError && error.code === 'unauthorized') {
      queryClient.setQueryData(SESSION, false)
    }
  }
  const queryClient: QueryClient = new QueryClient({
    queryCache: new QueryCache({ onError }),
    mutationCache: new MutationCache({ onError }),
    defaultOptions: { queries: { retry: false } },
  })
  return queryClient
}
