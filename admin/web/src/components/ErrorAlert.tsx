import Alert from '@mui/material/Alert'
import { describeError } from '../api/error'

/** Displays an error, if there is one. */
export function ErrorAlert({ error }: { error: unknown }) {
  return error ? <Alert severity="error">{describeError(error)}</Alert> : null
}
