import { createTheme } from '@mui/material/styles'

export const theme = createTheme({
  // Follows the settings of the system.
  colorSchemes: { light: true, dark: true },
  typography: { fontFamily: 'system-ui, sans-serif' },
})
