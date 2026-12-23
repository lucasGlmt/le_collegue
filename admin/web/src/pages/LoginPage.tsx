import Button from '@mui/material/Button'
import Paper from '@mui/material/Paper'
import Stack from '@mui/material/Stack'
import TextField from '@mui/material/TextField'
import Typography from '@mui/material/Typography'
import { useState } from 'react'
import { useLogIn } from '../api/session'
import { Centered } from '../components/Centered'
import { ErrorAlert } from '../components/ErrorAlert'

export function LoginPage() {
  const logIn = useLogIn()
  const [password, setPassword] = useState('')

  return (
    <Centered>
      <Paper
        component="form"
        sx={{ p: 4, width: '100%', maxWidth: 380 }}
        onSubmit={(event) => {
          event.preventDefault()
          logIn.mutate(password)
        }}
      >
        <Stack spacing={2}>
          <Typography variant="h5" component="h1">
            Le collègue
          </Typography>
          <TextField
            autoFocus
            type="password"
            autoComplete="current-password"
            label="Mot de passe"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
          />
          <ErrorAlert error={logIn.error} />
          <Button
            type="submit"
            variant="contained"
            loading={logIn.isPending}
            disabled={!password}
          >
            Se connecter
          </Button>
        </Stack>
      </Paper>
    </Centered>
  )
}
