import type { Action, Entry, Mission, MissionStatus } from './api/client'

export const STATUS_LABELS: Record<MissionStatus, string> = {
  draft: 'Brouillon',
  pending: 'Prête',
  active: 'Active',
  paused: 'En pause',
  completed: 'Terminée',
  cancelled: 'Annulée',
}

export function formatTime(time: string): string {
  return new Date(time).toLocaleString('fr-FR', { dateStyle: 'short', timeStyle: 'medium' })
}

/** What the agent is doing, or `null` if the status says it all. */
export function describeState({ state, status, running }: Mission): string | null {
  const isOver = status === 'completed' || status === 'cancelled'
  if (!running && !isOver) return "Arrêtée par une erreur, voir les logs de l'API"
  switch (state.type) {
    case 'ready':
      return 'Réfléchit…'
    case 'sleeping':
      return `Dort jusqu'au ${formatTime(state.until)}`
    case 'awaiting_approval':
      return 'Attend ton accord'
    case 'awaiting_answer':
      return 'Attend ta réponse'
    case 'idle':
      return 'Attend un message'
    case 'unassigned':
    case 'inactive':
      return null
  }
}

export interface Command {
  label: string
  actions: Action[]
}

/** What can be done on a mission, besides replying to its agent. */
export function commands(status: MissionStatus): Command[] {
  switch (status) {
    case 'draft':
      return [{ label: 'Démarrer', actions: [{ type: 'submit' }, { type: 'activate' }] }]
    case 'pending':
      return [{ label: 'Démarrer', actions: [{ type: 'activate' }] }]
    case 'active':
      return [{ label: 'Mettre en pause', actions: [{ type: 'pause' }] }]
    case 'paused':
      return [{ label: 'Reprendre', actions: [{ type: 'resume' }] }]
    case 'completed':
    case 'cancelled':
      return []
  }
}

type Report = Extract<Entry['event'], { type: 'mission_reported' }>['report']

function describeReport(report: Report): string {
  switch (report.type) {
    case 'said':
      return report.text
    case 'asked':
      return report.question
    case 'needs_approval':
      return `Attend ton accord pour utiliser ${report.skill}`
    case 'completed':
      return report.summary
  }
}

/** A title, and what it is about if there is something to say. */
export function describeEvent(event: Entry['event']): { title: string; details: string[] } {
  switch (event.type) {
    case 'skill_succeeded':
      return { title: `${event.skill} : réussi`, details: [event.input, event.output] }
    case 'skill_failed':
      return { title: `${event.skill} : échec`, details: [event.input, event.error] }
    case 'approval_requested':
      return { title: `${event.skill} : accord demandé`, details: [event.input] }
    case 'approval_granted':
      return { title: `${event.skill} : accord donné`, details: [] }
    case 'approval_denied':
      return { title: `${event.skill} : accord refusé`, details: [event.reason] }
    case 'human_asked':
      return { title: 'Question posée', details: [event.question] }
    case 'human_answered':
      return { title: 'Réponse reçue', details: [event.answer] }
    case 'human_said':
      return { title: 'Ton message', details: [event.text] }
    case 'requested':
      return { title: 'Demandé dans la conversation', details: [event.text] }
    case 'mission_reported':
      return { title: `Mission : ${event.objective}`, details: [describeReport(event.report)] }
    case 'agent_said':
      return { title: "Message de l'agent", details: [event.text] }
    case 'note_saved':
      return { title: `Note écrite : ${event.title}`, details: [event.text] }
    case 'note_deleted':
      return { title: `Note supprimée : ${event.title}`, details: [] }
    case 'note_rejected':
      return { title: `Note refusée : ${event.title}`, details: [event.error] }
    case 'brain_failed':
      return { title: 'Le LLM a échoué', details: [event.error] }
    case 'step_limit_reached':
      return { title: "Trop d'actions d'affilée : pause forcée", details: [] }
    case 'slept':
      return { title: `S'endort jusqu'au ${formatTime(event.until)}`, details: [] }
    case 'idled':
      return { title: 'Attend un message', details: [] }
    case 'assigned':
      return { title: `Confiée à ${event.colleague}`, details: [] }
    case 'unassigned':
      return { title: 'Retirée à son collègue', details: [] }
    case 'redefined':
      return { title: 'Nouvel objectif', details: [event.objective] }
    case 'completed':
      return { title: 'Mission terminée', details: [event.summary] }
  }
}
