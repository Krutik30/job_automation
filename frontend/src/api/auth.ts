/**
 * Accounts and sessions (Milestone 5.1). The session is an HttpOnly cookie
 * the page cannot read; the CSRF token from login / `me` is kept in memory
 * (see `setCsrfToken`). Nothing here touches localStorage.
 */
import { request } from './jobs'
import { setCsrfToken } from './config'

export interface User {
  id: string
  email: string
  display_name?: string | null
  role: 'admin' | 'user'
  enabled: boolean
  must_change_password: boolean
  last_login_at?: string | null
  created_at: string
  updated_at: string
}

interface MeResponse {
  user: User
  csrf_token: string
  session_expires_at?: string | null
}

export interface SetupStatus {
  needs_setup: boolean
  setup_enabled: boolean
}

export interface Session {
  id: string
  created_at: string
  last_seen_at: string
  expires_at: string
  user_agent?: string | null
  current: boolean
}

export interface AccountSettings {
  auto_prepare_on_interest: boolean | null
  auto_prepare_default: boolean
}

const signedIn = (r: MeResponse): User => {
  setCsrfToken(r.csrf_token)
  return r.user
}

export const getSetupStatus = () => request<SetupStatus>('/auth/setup-status')
export const setup = async (body: { setup_token: string; email: string; display_name?: string; password: string }) =>
  signedIn(await request<MeResponse>('/auth/setup', { method: 'POST', body: JSON.stringify(body) }))
export const login = async (email: string, password: string) =>
  signedIn(await request<MeResponse>('/auth/login', { method: 'POST', body: JSON.stringify({ email, password }) }))
/** Current user, or null when not signed in (no 401 event is needed). */
export async function me(): Promise<User | null> {
  try {
    return signedIn(await request<MeResponse>('/auth/me'))
  } catch {
    return null
  }
}
export async function logout() {
  try {
    await request<void>('/auth/logout', { method: 'POST' })
  } finally {
    setCsrfToken(null)
  }
}
export async function logoutAll() {
  try {
    await request<{ revoked: number }>('/auth/logout-all', { method: 'POST' })
  } finally {
    setCsrfToken(null)
  }
}
export const changePassword = (current_password: string, new_password: string) =>
  request<void>('/auth/password', { method: 'POST', body: JSON.stringify({ current_password, new_password }) })
export const completeReset = (token: string, new_password: string) =>
  request<void>('/auth/reset', { method: 'POST', body: JSON.stringify({ token, new_password }) })
export const listSessions = () => request<Session[]>('/auth/sessions')
export const revokeSession = (id: string) => request<void>(`/auth/sessions/${id}`, { method: 'DELETE' })
export const getAccountSettings = () => request<AccountSettings>('/account/settings')
export const updateAccountSettings = (auto_prepare_on_interest: boolean | null) =>
  request<AccountSettings>('/account/settings', { method: 'PUT', body: JSON.stringify({ auto_prepare_on_interest }) })

// --- Admin: accounts only ---------------------------------------------------
export const listUsers = () => request<User[]>('/admin/users')
export const createUser = (body: { email: string; display_name?: string; password: string; role: 'admin' | 'user' }) =>
  request<User>('/admin/users', { method: 'POST', body: JSON.stringify(body) })
export const updateUser = (id: string, body: { display_name?: string | null; email?: string; role?: 'admin' | 'user'; enabled?: boolean }) =>
  request<User>(`/admin/users/${id}`, { method: 'PUT', body: JSON.stringify(body) })
export const issueReset = (id: string) =>
  request<{ token: string; expires_at: string; note: string }>(`/admin/users/${id}/reset`, { method: 'POST' })
export const revokeUserSessions = (id: string) =>
  request<{ revoked: number }>(`/admin/users/${id}/revoke-sessions`, { method: 'POST' })

/** Minimum length enforced by the backend (Argon2id hashing). */
export const MIN_PASSWORD = 12
