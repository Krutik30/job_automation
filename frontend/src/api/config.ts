/**
 * Backend environments and authentication.
 *
 * Backends are listed explicitly at build time; the frontend never guesses
 * an address (a phone cannot reach "localhost").
 *
 * - `VITE_BACKENDS` (JSON, public): e.g.
 *   `[{"id":"oracle","name":"Oracle Cloud","url":"https://api.example.com"},
 *     {"id":"local","name":"Local PC","url":"http://127.0.0.1:3000"}]`
 * - `VITE_DEFAULT_BACKEND`: id selected until you choose another.
 * - `VITE_API_BASE_URL`: single-backend shorthand (used when VITE_BACKENDS is
 *   unset). Empty = same origin (`/api/v1` through the Vite dev proxy).
 *
 * Extra backends can be added in Operations → Configuration; they are
 * remembered in this browser (names and URLs only — never credentials).
 *
 * The selected backend is remembered in this browser. Each backend keeps
 * its own database, its own user accounts and its own AI worker routing:
 * switching only changes where requests go — nothing is copied, merged or
 * migrated, and you sign in to each backend separately.
 *
 * Authentication (Milestone 5.1): an HttpOnly session cookie set by the
 * backend (`credentials: 'include'`) plus a CSRF token kept in memory only.
 * No password, session or token is ever written to localStorage.
 */
export interface BackendConfig {
  id: string
  name: string
  /** Origin of the backend, without /api/v1. Empty = same origin. */
  url: string
  /** Added in this browser (editable/removable), not from the build. */
  custom?: boolean
}

export const isHttpUrl = (u: string) => u === '' || /^https?:\/\/[^\s/]+(\/.*)?$/i.test(u)

function parseBackends(): BackendConfig[] {
  const raw = (import.meta.env.VITE_BACKENDS ?? '').trim()
  if (raw) {
    try {
      const list = (JSON.parse(raw) as unknown[])
        .filter((b): b is BackendConfig => {
          const x = b as Partial<BackendConfig>
          return typeof x?.id === 'string' && typeof x?.name === 'string' && typeof x?.url === 'string' && isHttpUrl(x.url.trim())
        })
        .map((b) => ({ id: b.id.trim(), name: b.name.trim(), url: b.url.trim().replace(/\/+$/, '') }))
      if (list.length) return list
    } catch {
      console.warn('VITE_BACKENDS is not valid JSON; using VITE_API_BASE_URL')
    }
  }
  const url = (import.meta.env.VITE_API_BASE_URL ?? '').trim().replace(/\/+$/, '')
  let name = 'This server'
  try {
    if (url) name = new URL(url).host
  } catch {
    name = url
  }
  return [{ id: 'default', name, url }]
}

const BUILT_IN: BackendConfig[] = parseBackends()
const SELECTED_KEY = 'jsos_backend'
const CUSTOM_KEY = 'jsos_custom_backends'
const DEFAULT_KEY = 'jsos_default_backend'

function storageGet(key: string): string | null {
  try {
    return localStorage.getItem(key)
  } catch {
    return null
  }
}
function storageSet(key: string, value: string | null) {
  try {
    if (value) localStorage.setItem(key, value)
    else localStorage.removeItem(key)
  } catch {
    /* storage unavailable */
  }
}

function loadCustom(): BackendConfig[] {
  try {
    const list = JSON.parse(storageGet(CUSTOM_KEY) ?? '[]') as unknown[]
    return list
      .filter((b): b is BackendConfig => {
        const x = b as Partial<BackendConfig>
        return typeof x?.id === 'string' && typeof x?.name === 'string' && typeof x?.url === 'string' && isHttpUrl(x.url)
      })
      .filter((b) => !BUILT_IN.some((x) => x.id === b.id))
      .map((b) => ({ id: b.id, name: b.name, url: b.url, custom: true }))
  } catch {
    return []
  }
}

/** Build-time backends followed by the ones added in this browser. */
export const BACKENDS: BackendConfig[] = [...BUILT_IN, ...loadCustom()]

export interface BackendInput {
  name: string
  url: string
}

/** Validate a backend entered in the UI. Returns an error message or null. */
export function validateBackend(input: BackendInput, editingId?: string): string | null {
  const name = input.name.trim()
  const url = input.url.trim().replace(/\/+$/, '')
  if (!name || name.length > 60) return 'Name: 1–60 characters.'
  if (!url) return 'Enter the backend URL (for example https://api.example.com).'
  if (!isHttpUrl(url)) return 'The URL must start with http:// or https:// and contain no spaces.'
  if (/\/api\/v1$/i.test(url)) return 'Enter the origin only, without /api/v1.'
  if (url.startsWith('http://') && !isLoopback(url)) return 'Use https:// for any backend that is not on this computer.'
  if (BACKENDS.some((b) => b.id !== editingId && b.url === url)) return 'This backend is already listed.'
  return null
}

function saveCustom(list: BackendConfig[]) {
  storageSet(CUSTOM_KEY, JSON.stringify(list.map(({ id, name, url }) => ({ id, name, url }))))
}

/** Add, edit or remove a browser-local backend. The page reloads so the
 *  list stays consistent everywhere. */
export function addBackend(input: BackendInput): string | null {
  const error = validateBackend(input)
  if (error) return error
  const id = `custom-${Date.now().toString(36)}`
  saveCustom([...BACKENDS.filter((b) => b.custom), { id, name: input.name.trim(), url: input.url.trim().replace(/\/+$/, ''), custom: true }])
  window.location.reload()
  return null
}
export function editBackend(id: string, input: BackendInput): string | null {
  const error = validateBackend(input, id)
  if (error) return error
  saveCustom(BACKENDS.filter((b) => b.custom).map((b) => (b.id === id ? { ...b, name: input.name.trim(), url: input.url.trim().replace(/\/+$/, '') } : b)))
  window.location.reload()
  return null
}
export function removeBackend(id: string) {
  saveCustom(BACKENDS.filter((b) => b.custom && b.id !== id))
  if (storageGet(SELECTED_KEY) === id) storageSet(SELECTED_KEY, null)
  if (storageGet(DEFAULT_KEY) === id) storageSet(DEFAULT_KEY, null)
  window.location.reload()
}

/** Default backend for this browser (used until another is chosen). */
export const defaultBackendId = (): string =>
  storageGet(DEFAULT_KEY) ?? ((import.meta.env.VITE_DEFAULT_BACKEND ?? '').trim() || BACKENDS[0].id)
export function setDefaultBackend(id: string) {
  if (BACKENDS.some((b) => b.id === id)) storageSet(DEFAULT_KEY, id)
}

function pickBackend(): BackendConfig {
  const chosen = storageGet(SELECTED_KEY)
  const fallback = defaultBackendId()
  return BACKENDS.find((b) => b.id === chosen) ?? BACKENDS.find((b) => b.id === fallback) ?? BACKENDS[0]
}

/** The backend this page talks to (fixed for the page's lifetime). */
export const ACTIVE_BACKEND: BackendConfig = pickBackend()
export const API_BASE = `${ACTIVE_BACKEND.url}/api/v1`

/** A loopback URL: reachable only from the computer running that backend. */
export function isLoopback(url: string): boolean {
  if (!url) return ['localhost', '127.0.0.1', '[::1]'].includes(window.location.hostname)
  try {
    return ['localhost', '127.0.0.1', '[::1]'].includes(new URL(url).hostname)
  } catch {
    return false
  }
}

/** Switch backend: remembered, then the page reloads so no state from the
 *  previous backend (and its database) stays in memory. */
export function switchBackend(id: string) {
  if (!BACKENDS.some((b) => b.id === id)) return
  storageSet(SELECTED_KEY, id)
  window.location.hash = '#/home'
  window.location.reload()
}

export interface Probe {
  ok: boolean
  deployment?: string
  version?: string
  error?: string
}

/** Reachability from THIS device (public /health, 4 s timeout). */
export async function probeBackend(b: BackendConfig): Promise<Probe> {
  const controller = new AbortController()
  const timer = setTimeout(() => controller.abort(), 4000)
  try {
    const response = await fetch(`${b.url}/api/v1/health`, { signal: controller.signal })
    if (!response.ok) return { ok: false, error: `HTTP ${response.status}` }
    const body = (await response.json()) as { deployment?: string; version?: string }
    return { ok: true, deployment: body.deployment, version: body.version }
  } catch {
    return { ok: false, error: isLoopback(b.url) ? 'Not reachable from this device (it runs on another computer, or is stopped)' : 'Not reachable' }
  } finally {
    clearTimeout(timer)
  }
}

export const UNAUTHORIZED_EVENT = 'jsos:unauthorized'

/** CSRF token for this page's session: memory only (lost on reload, then
 *  fetched again from `GET /auth/me`). */
let csrfToken: string | null = null
export const setCsrfToken = (token: string | null) => {
  csrfToken = token
}

const SAFE_METHODS = new Set(['GET', 'HEAD', 'OPTIONS'])

/** `fetch` with the session cookie and the CSRF header. A 401 asks the app
 *  to show the sign-in screen. */
export async function authFetch(input: string, init: RequestInit = {}): Promise<Response> {
  const headers = new Headers(init.headers)
  const method = (init.method ?? 'GET').toUpperCase()
  if (!SAFE_METHODS.has(method) && csrfToken) headers.set('X-CSRF-Token', csrfToken)
  const response = await fetch(input, { ...init, headers, credentials: 'include' })
  if (response.status === 401) window.dispatchEvent(new Event(UNAUTHORIZED_EVENT))
  return response
}

// Remove the pre-5.1 shared access token if an older build stored one.
storageSet(`jsos_api_token:${ACTIVE_BACKEND.id}`, null)
