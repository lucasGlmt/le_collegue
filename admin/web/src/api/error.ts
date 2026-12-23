/** A failure told by a server, with a code meant for programs. */
export class ApiError extends Error {
  readonly status: number
  readonly code: string

  constructor(status: number, code: string, message: string) {
    super(message)
    this.status = status
    this.code = code
  }

  /** Reads the body of a failed response, whatever it is. */
  static from(status: number, body: unknown): ApiError {
    const { code, message } = (body ?? {}) as { code?: string; message?: string }
    return new ApiError(status, code ?? 'unknown', message ?? `erreur ${status}`)
  }
}

const MESSAGES: Record<string, string> = {
  agent_stopped: "L'agent s'est arrêté à cause d'une erreur : regarde les logs de l'API.",
  api_refused: "L'API refuse le jeton : API_TOKEN doit être le même pour les deux programmes.",
  api_unreachable: "L'API ne répond pas : est-elle lancée ?",
  internal: "Erreur interne : regarde les logs de l'API.",
  invalid_transition: "Ce n'est plus possible : la mission a changé.",
  mission_over: 'La mission est terminée.',
  nothing_pending: "L'agent n'attend plus de réponse.",
  outdated_request: 'La demande a changé : relis-la avant de répondre.',
  too_many_failures: "Trop d'essais : réessaie dans une minute.",
  unknown_mission: "Cette mission n'existe pas.",
  wrong_password: 'Mot de passe incorrect.',
}

export function describeError(error: unknown): string {
  if (error instanceof ApiError) return MESSAGES[error.code] ?? error.message
  // What browsers throw when there is no answer at all.
  return "Le serveur d'administration ne répond pas."
}
