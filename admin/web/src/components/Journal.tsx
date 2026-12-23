import Button from '@mui/material/Button'
import Divider from '@mui/material/Divider'
import Stack from '@mui/material/Stack'
import Typography from '@mui/material/Typography'
import { useState } from 'react'
import type { Entry, Mission } from '../api/client'
import { useJournal } from '../api/hooks'
import { describeEvent, formatTime } from '../labels'
import { ErrorAlert } from './ErrorAlert'
import { RawText } from './RawText'

/** What happened during a mission, newest first. */
export function Journal({ mission }: { mission: Mission }) {
  const [pages, setPages] = useState(1)
  const { entries, error, hasMore } = useJournal(mission.id, mission.journal_len, pages)

  return (
    <Stack spacing={2} divider={<Divider />}>
      {mission.journal_len === 0 && (
        <Typography color="text.secondary">Rien pour l'instant.</Typography>
      )}
      {error && <ErrorAlert error={error} />}
      {entries.map((entry) => (
        <JournalEntry key={entry.position} entry={entry} />
      ))}
      {hasMore && <Button onClick={() => setPages(pages + 1)}>Voir plus ancien</Button>}
    </Stack>
  )
}

function JournalEntry({ entry }: { entry: Entry }) {
  const { title, details } = describeEvent(entry.event)
  return (
    <Stack spacing={1}>
      <Stack direction="row" sx={{ justifyContent: 'space-between', gap: 2 }}>
        <Typography variant="subtitle2">{title}</Typography>
        <Typography variant="caption" color="text.secondary" sx={{ whiteSpace: 'nowrap' }}>
          {formatTime(entry.at)}
        </Typography>
      </Stack>
      {details.filter(Boolean).map((text, index) => (
        <RawText key={index} maxHeight={160}>
          {text}
        </RawText>
      ))}
    </Stack>
  )
}
