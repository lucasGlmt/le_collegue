import Chip, { type ChipProps } from '@mui/material/Chip'
import type { MissionStatus } from '../api/client'
import { STATUS_LABELS } from '../labels'

const COLORS: Record<MissionStatus, ChipProps['color']> = {
  draft: 'default',
  pending: 'info',
  active: 'success',
  paused: 'warning',
  completed: 'primary',
  cancelled: 'default',
}

export function StatusChip({ status }: { status: MissionStatus }) {
  return <Chip size="small" color={COLORS[status]} label={STATUS_LABELS[status]} />
}
