import Box from '@mui/material/Box'
import type { ReactNode } from 'react'

export function Centered({ children }: { children: ReactNode }) {
  return (
    <Box sx={{ minHeight: '100vh', display: 'grid', placeItems: 'center', p: 2 }}>{children}</Box>
  )
}
