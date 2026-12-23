import Button from '@mui/material/Button'
import Dialog from '@mui/material/Dialog'
import DialogActions from '@mui/material/DialogActions'
import DialogContent from '@mui/material/DialogContent'
import DialogTitle from '@mui/material/DialogTitle'
import MenuItem from '@mui/material/MenuItem'
import Stack from '@mui/material/Stack'
import TextField from '@mui/material/TextField'
import { useState } from 'react'
import { useNavigate } from 'react-router'
import type { Colleague } from '../api/client'
import { useCreateColleague, useCreateMission } from '../api/hooks'
import { ErrorAlert } from './ErrorAlert'

const NEW = 'new'

interface Props {
  colleagues: Colleague[]
  onClose: () => void
}

/** Creates a mission as a draft: it is started from its page. */
export function NewMissionDialog({ colleagues, onClose }: Props) {
  const navigate = useNavigate()
  const createColleague = useCreateColleague()
  const createMission = useCreateMission()
  const [colleagueId, setColleagueId] = useState(colleagues[0]?.id ?? NEW)
  const [name, setName] = useState('')
  const [objective, setObjective] = useState('')

  const isPending = createColleague.isPending || createMission.isPending
  const isComplete = objective.trim() && (colleagueId !== NEW || name.trim())
  // It is created before the mission, so it may not be in the list yet.
  const created = createColleague.data
  const choices =
    created && !colleagues.some(({ id }) => id === created.id)
      ? [...colleagues, created]
      : colleagues

  async function create() {
    try {
      let id = colleagueId
      if (id === NEW) {
        id = (await createColleague.mutateAsync(name.trim())).id
        // Not to create it again if the mission fails.
        setColleagueId(id)
      }
      const mission = await createMission.mutateAsync({
        colleagueId: id,
        objective: objective.trim(),
      })
      onClose()
      navigate(`/missions/${mission.id}`)
    } catch {
      // Displayed below.
    }
  }

  return (
    <Dialog open fullWidth onClose={isPending ? undefined : onClose}>
      <form
        onSubmit={(event) => {
          event.preventDefault()
          void create()
        }}
      >
        <DialogTitle>Nouvelle mission</DialogTitle>
        <DialogContent>
          <Stack spacing={2} sx={{ pt: 1 }}>
            <TextField
              select
              label="Collègue"
              value={colleagueId}
              onChange={(event) => setColleagueId(event.target.value)}
            >
              {choices.map(({ id, name }) => (
                <MenuItem key={id} value={id}>
                  {name}
                </MenuItem>
              ))}
              <MenuItem value={NEW}>Nouveau collègue…</MenuItem>
            </TextField>
            {colleagueId === NEW && (
              <TextField
                label="Nom du collègue"
                value={name}
                onChange={(event) => setName(event.target.value)}
              />
            )}
            <TextField
              label="Objectif"
              placeholder="Chaque matin, lis… et écris un résumé dans…"
              multiline
              minRows={4}
              value={objective}
              onChange={(event) => setObjective(event.target.value)}
            />
            <ErrorAlert error={createColleague.error ?? createMission.error} />
          </Stack>
        </DialogContent>
        <DialogActions>
          <Button disabled={isPending} onClick={onClose}>
            Fermer
          </Button>
          <Button type="submit" variant="contained" loading={isPending} disabled={!isComplete}>
            Créer le brouillon
          </Button>
        </DialogActions>
      </form>
    </Dialog>
  )
}
