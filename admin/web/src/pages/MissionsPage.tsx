import Button from '@mui/material/Button'
import Card from '@mui/material/Card'
import CardActionArea from '@mui/material/CardActionArea'
import CardContent from '@mui/material/CardContent'
import CircularProgress from '@mui/material/CircularProgress'
import Stack from '@mui/material/Stack'
import Typography from '@mui/material/Typography'
import { useState } from 'react'
import { Link } from 'react-router'
import type { Mission } from '../api/client'
import { useColleagues, useMissions } from '../api/hooks'
import { ErrorAlert } from '../components/ErrorAlert'
import { NewMissionDialog } from '../components/NewMissionDialog'
import { PendingRequest } from '../components/PendingRequest'
import { StatusChip } from '../components/StatusChip'
import { describeState } from '../labels'

const isWaiting = ({ state }: Mission) =>
  state.type === 'awaiting_approval' || state.type === 'awaiting_answer'

export function MissionsPage() {
  const missions = useMissions()
  const colleagues = useColleagues()
  const [creating, setCreating] = useState(false)

  const nameOf = (mission: Mission) =>
    mission.colleague_id
      ? (colleagues.data?.find(({ id }) => id === mission.colleague_id)?.name ?? '…')
      : 'Sans collègue'
  const newestFirst = [...(missions.data ?? [])].reverse()
  const waiting = newestFirst.filter(isWaiting)

  return (
    <Stack spacing={3}>
      <ErrorAlert error={missions.error ?? colleagues.error} />

      {waiting.length > 0 && (
        <Stack component="section" spacing={2}>
          <Typography variant="h5" component="h2">
            On t'attend ({waiting.length})
          </Typography>
          {waiting.map((mission) => (
            <Stack key={mission.id} spacing={1}>
              <MissionCard mission={mission} colleague={nameOf(mission)} />
              <PendingRequest mission={mission} />
            </Stack>
          ))}
        </Stack>
      )}

      <Stack component="section" spacing={2}>
        <Stack direction="row" sx={{ justifyContent: 'space-between', alignItems: 'center' }}>
          <Typography variant="h5" component="h2">
            Missions
          </Typography>
          <Button
            variant="contained"
            disabled={!colleagues.data}
            onClick={() => setCreating(true)}
          >
            Nouvelle mission
          </Button>
        </Stack>
        {missions.isPending && <CircularProgress sx={{ alignSelf: 'center' }} />}
        {missions.data?.length === 0 && (
          <Typography color="text.secondary">Aucune mission pour l'instant.</Typography>
        )}
        {newestFirst
          .filter((mission) => !isWaiting(mission))
          .map((mission) => (
            <MissionCard key={mission.id} mission={mission} colleague={nameOf(mission)} />
          ))}
      </Stack>

      {creating && colleagues.data && (
        <NewMissionDialog colleagues={colleagues.data} onClose={() => setCreating(false)} />
      )}
    </Stack>
  )
}

function MissionCard({ mission, colleague }: { mission: Mission; colleague: string }) {
  return (
    <Card variant="outlined">
      <CardActionArea component={Link} to={`/missions/${mission.id}`}>
        <CardContent>
          <Stack direction="row" spacing={1} sx={{ alignItems: 'center', mb: 1 }}>
            <StatusChip status={mission.status} />
            <Typography variant="subtitle2">{colleague}</Typography>
            <Typography variant="body2" color="text.secondary">
              {describeState(mission)}
            </Typography>
          </Stack>
          <Typography
            sx={{
              display: '-webkit-box',
              WebkitLineClamp: 2,
              WebkitBoxOrient: 'vertical',
              overflow: 'hidden',
            }}
          >
            {mission.objective}
          </Typography>
        </CardContent>
      </CardActionArea>
    </Card>
  )
}
