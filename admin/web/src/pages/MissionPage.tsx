import CircularProgress from '@mui/material/CircularProgress'
import Stack from '@mui/material/Stack'
import Typography from '@mui/material/Typography'
import { useParams } from 'react-router'
import { useColleagues, useMission } from '../api/hooks'
import { ErrorAlert } from '../components/ErrorAlert'
import { Journal } from '../components/Journal'
import { MissionCommands } from '../components/MissionCommands'
import { PendingRequest } from '../components/PendingRequest'
import { StatusChip } from '../components/StatusChip'
import { describeState } from '../labels'

export function MissionPage() {
  const { id = '' } = useParams()
  const { data: mission, error } = useMission(id)
  const colleagues = useColleagues()

  if (!mission) return error ? <ErrorAlert error={error} /> : <CircularProgress />
  const colleague = colleagues.data?.find(({ id }) => id === mission.colleague_id)

  return (
    <Stack spacing={3}>
      <ErrorAlert error={error} />
      <Stack spacing={1}>
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
          <StatusChip status={mission.status} />
          <Typography variant="body2" color="text.secondary">
            {describeState(mission)}
          </Typography>
        </Stack>
        <Typography variant="h5" component="h1">
          {mission.colleague_id ? `Mission confiée à ${colleague?.name ?? '…'}` : 'Mission sans collègue'}
        </Typography>
        <Typography sx={{ whiteSpace: 'pre-wrap' }}>{mission.objective}</Typography>
      </Stack>
      <PendingRequest mission={mission} />
      <MissionCommands mission={mission} />
      <Stack component="section" spacing={2}>
        <Typography variant="h6" component="h2">
          Journal
        </Typography>
        <Journal mission={mission} />
      </Stack>
    </Stack>
  )
}
