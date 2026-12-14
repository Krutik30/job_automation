
import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

export default defineConfig({
  plugins: [react()],
  server: {
    port: 5173,
    // The Help page bundles the user guide from ../docs/user-guide (single
    // source for GitHub and the app). Allow only that folder outside the
    // frontend root.
    fs: { allow: ['.', '../docs/user-guide'] },
    proxy: {
      '/api': {
        // The local development compose stack points this at its backend
        // container; otherwise the backend runs on this machine.
        target: process.env.VITE_PROXY_TARGET ?? 'http://127.0.0.1:3000',
        changeOrigin: true,
      },
    },
  },
})
