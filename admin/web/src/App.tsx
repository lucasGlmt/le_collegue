import CircularProgress from '@mui/material/CircularProgress'
import CssBaseline from '@mui/material/CssBaseline'
import { ThemeProvider } from '@mui/material/styles'
import { QueryClientProvider } from '@tanstack/react-query'
import { useState } from 'react'
import { BrowserRouter, Route, Routes } from 'react-router'
import { createQueryClient } from './api/queryClient'
import { useSession } from './api/session'
import { Centered } from './components/Centered'
import { ErrorAlert } from './components/ErrorAlert'
import { Layout } from './components/Layout'
import { LoginPage } from './pages/LoginPage'
import { MissionPage } from './pages/MissionPage'
import { MissionsPage } from './pages/MissionsPage'
import { theme } from './theme'

export function App() {
  const [queryClient] = useState(createQueryClient)
  return (
    <ThemeProvider theme={theme}>
      <CssBaseline />
      <QueryClientProvider client={queryClient}>
        <Pages />
      </QueryClientProvider>
    </ThemeProvider>
  )
}

function Pages() {
  const session = useSession()

  if (session.data === undefined) {
    return (
      <Centered>
        {session.error ? <ErrorAlert error={session.error} /> : <CircularProgress />}
      </Centered>
    )
  }
  if (!session.data) return <LoginPage />
  return (
    <BrowserRouter>
      <Routes>
        <Route element={<Layout />}>
          <Route path="/missions/:id" element={<MissionPage />} />
          <Route path="*" element={<MissionsPage />} />
        </Route>
      </Routes>
    </BrowserRouter>
  )
}
