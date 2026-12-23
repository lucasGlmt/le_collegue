import {
  keepPreviousData,
  useMutation,
  useQueries,
  useQuery,
  useQueryClient,
} from '@tanstack/react-query'
import { type Action, type Mission, api } from './client'

/** Agents act on their own: what they do is looked at regularly. */
const REFRESH = 3_000
export const JOURNAL_PAGE = 50

export function useColleagues() {
  return useQuery({ queryKey: ['colleagues'], queryFn: api.colleagues })
}

export function useMissions() {
  return useQuery({ queryKey: ['missions'], queryFn: api.missions, refetchInterval: REFRESH })
}

export function useMission(id: string) {
  return useQuery({
    queryKey: ['missions', id],
    queryFn: () => api.mission(id),
    refetchInterval: REFRESH,
  })
}

/** The `pages` last pages of a journal of `length` entries, newest entry first. */
export function useJournal(id: string, length: number, pages: number) {
  const last = Math.ceil(length / JOURNAL_PAGE)
  const first = Math.max(0, last - pages)
  const results = useQueries({
    queries: Array.from({ length: last - first }, (_, index) => {
      const from = (first + index) * JOURNAL_PAGE
      const limit = Math.min(JOURNAL_PAGE, length - from)
      return {
        queryKey: ['journal', id, from, limit],
        queryFn: () => api.journal(id, from, limit),
        // Entries are only added, never changed.
        staleTime: Infinity,
        placeholderData: keepPreviousData,
      }
    }),
  })
  return {
    entries: results.flatMap(({ data }) => data?.entries ?? []).reverse(),
    error: results.find(({ error }) => error)?.error ?? null,
    hasMore: first > 0,
  }
}

/** Does actions one after the other. */
export function useAct(id: string) {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: async (actions: Action[]) => {
      let mission: Mission | undefined
      for (const action of actions) mission = await api.act(id, action)
      return mission
    },
    onSuccess: (mission) => queryClient.setQueryData(['missions', id], mission),
    // Failures often mean that what is displayed is outdated.
    onSettled: () => queryClient.invalidateQueries({ queryKey: ['missions'] }),
  })
}

export function useCreateColleague() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: api.createColleague,
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ['colleagues'] }),
  })
}

export function useCreateMission() {
  const queryClient = useQueryClient()
  return useMutation({
    mutationFn: ({ colleagueId, objective }: { colleagueId: string; objective: string }) =>
      api.createMission(colleagueId, objective),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ['missions'] }),
  })
}
