import Box from '@mui/material/Box'

/** A text written by an agent or found on the web, displayed exactly as it is. */
export function RawText({ children, maxHeight }: { children: string; maxHeight?: number }) {
  return (
    <Box
      component="pre"
      // Can be scrolled with the keyboard.
      tabIndex={0}
      sx={{
        m: 0,
        p: 1.5,
        maxHeight,
        overflow: 'auto',
        whiteSpace: 'pre-wrap',
        overflowWrap: 'anywhere',
        fontSize: 13,
        borderRadius: 1,
        bgcolor: 'action.hover',
      }}
    >
      {children}
    </Box>
  )
}
