import { useSyncExternalStore } from 'react'

/** Browser connectivity (navigator.onLine). "Online" only means a network
 *  exists — the backend can still be unreachable; API errors cover that. */
function subscribe(callback: () => void) {
  window.addEventListener('online', callback)
  window.addEventListener('offline', callback)
  return () => {
    window.removeEventListener('online', callback)
    window.removeEventListener('offline', callback)
  }
}

export function useOnline(): boolean {
  return useSyncExternalStore(subscribe, () => navigator.onLine, () => true)
}

/**
 * Register the service worker (public/sw.js) in production builds only, so
 * the Vite dev server is never served stale modules. Service workers need a
 * secure context: localhost, or HTTPS when opened from another device.
 */
export function registerServiceWorker() {
  if (!import.meta.env.PROD || !('serviceWorker' in navigator)) return
  window.addEventListener('load', () => {
    navigator.serviceWorker.register('/sw.js').catch((error: unknown) => {
      console.warn('Service worker registration failed', error)
    })
  })
}
