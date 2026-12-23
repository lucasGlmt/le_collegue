import Button from '@mui/material/Button'
import Dialog from '@mui/material/Dialog'
import DialogActions from '@mui/material/DialogActions'
import DialogContent from '@mui/material/DialogContent'
import DialogContentText from '@mui/material/DialogContentText'
import DialogTitle from '@mui/material/DialogTitle'
import Stack from '@mui/material/Stack'
import { useState } from 'react'
import type { Mission } from '../api/client'
import { useAct } from '../api/hooks'
import { commands } from '../labels'
import { ErrorAlert } from './ErrorAlert'

export function MissionCommands({ mission }: { mission: Mission }) {
  const act = useAct(mission.id)
  const [cancelling, setCancelling] = useState(false)
  const available = commands(mission.status)
  const close = () => setCancelling(false)

  if (available.length === 0) return null
  return (
    <Stack spacing={1}>
      <Stack direction="row" spacing={1}>
        {available.map(({ label, actions }) => (
          <Button
            key={label}
            variant="outlined"
            loading={act.isPending}
            onClick={() => act.mutate(actions)}
          >
            {label}
          </Button>
        ))}
        <Button color="error" disabled={act.isPending} onClick={() => setCancelling(true)}>
          Annuler la mission
        </Button>
      </Stack>
      <ErrorAlert error={act.error} />
      <Dialog open={cancelling} onClose={close}>
        <DialogTitle>Annuler cette mission ?</DialogTitle>
        <DialogContent>
          <DialogContentText>
            C'est définitif : elle ne pourra pas reprendre. Son journal est conservé.
          </DialogContentText>
        </DialogContent>
        <DialogActions>
          <Button onClick={close}>Garder la mission</Button>
          <Button
            color="error"
            onClick={() => {
              close()
              act.mutate([{ type: 'cancel' }])
            }}
          >
            Annuler la mission
          </Button>
        </DialogActions>
      </Dialog>
    </Stack>
  )
}
