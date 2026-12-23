import Button from '@mui/material/Button'
import Card from '@mui/material/Card'
import CardContent from '@mui/material/CardContent'
import Stack from '@mui/material/Stack'
import TextField from '@mui/material/TextField'
import Typography from '@mui/material/Typography'
import { useState } from 'react'
import type { Mission } from '../api/client'
import { useAct } from '../api/hooks'
import { ErrorAlert } from './ErrorAlert'
import { RawText } from './RawText'

/** What the agent of a mission asks to the human, if anything. */
export function PendingRequest({ mission }: { mission: Mission }) {
  const { state } = mission
  switch (state.type) {
    // The key resets the form when the request changes.
    case 'awaiting_approval':
      return <Approval key={state.request} id={mission.id} {...state} />
    case 'awaiting_answer':
      return <Question key={state.request} id={mission.id} {...state} />
    default:
      return null
  }
}

interface ApprovalProps {
  id: string
  request: number
  skill: string
  input: string
}

function Approval({ id, request, skill, input }: ApprovalProps) {
  const act = useAct(id)
  const [reason, setReason] = useState<string | null>(null)

  return (
    <Card variant="outlined" sx={{ borderColor: 'warning.main' }}>
      <CardContent component={Stack} spacing={2}>
        <Typography>
          L'agent veut utiliser <strong>{skill}</strong> avec exactement ceci :
        </Typography>
        <RawText maxHeight={400}>{input}</RawText>
        {reason === null ? (
          <Stack direction="row" spacing={1}>
            <Button
              variant="contained"
              loading={act.isPending}
              onClick={() => act.mutate([{ type: 'approve', request }])}
            >
              Approuver
            </Button>
            <Button disabled={act.isPending} onClick={() => setReason('')}>
              Refuser…
            </Button>
          </Stack>
        ) : (
          <Stack
            component="form"
            spacing={1}
            onSubmit={(event) => {
              event.preventDefault()
              act.mutate([{ type: 'deny', request, reason: reason.trim() || 'refusé' }])
            }}
          >
            <TextField
              autoFocus
              label="Raison, transmise à l'agent (facultative)"
              value={reason}
              onChange={(event) => setReason(event.target.value)}
            />
            <Stack direction="row" spacing={1}>
              <Button type="submit" variant="contained" color="error" loading={act.isPending}>
                Refuser
              </Button>
              <Button disabled={act.isPending} onClick={() => setReason(null)}>
                Retour
              </Button>
            </Stack>
          </Stack>
        )}
        <ErrorAlert error={act.error} />
      </CardContent>
    </Card>
  )
}

function Question({ id, request, question }: { id: string; request: number; question: string }) {
  const act = useAct(id)
  const [answer, setAnswer] = useState('')

  return (
    <Card variant="outlined" sx={{ borderColor: 'warning.main' }}>
      <CardContent
        component="form"
        onSubmit={(event) => {
          event.preventDefault()
          act.mutate([{ type: 'answer', request, answer: answer.trim() }])
        }}
      >
        <Stack spacing={2}>
          <Typography>L'agent te demande :</Typography>
          <RawText maxHeight={400}>{question}</RawText>
          <TextField
            label="Ta réponse"
            multiline
            value={answer}
            onChange={(event) => setAnswer(event.target.value)}
          />
          <Button
            type="submit"
            variant="contained"
            loading={act.isPending}
            disabled={!answer.trim()}
            sx={{ alignSelf: 'start' }}
          >
            Répondre
          </Button>
          <ErrorAlert error={act.error} />
        </Stack>
      </CardContent>
    </Card>
  )
}
