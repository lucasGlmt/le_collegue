import react from '@vitejs/plugin-react'
import { defineConfig } from 'vitest/config'

const admin = 'http://127.0.0.1:4000'

export default defineConfig({
  plugins: [react()],
  // During development, the admin server only answers these routes.
  server: { proxy: { '/api': admin, '/session': admin } },
  test: { environment: 'jsdom', globals: true },
})
