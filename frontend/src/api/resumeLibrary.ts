import { API_BASE as API, authFetch } from './config'

/** Resume Store (docs/architecture/RESUME_STORE.md). */
export type ArtifactFormat = 'pdf' | 'docx' | 'html' | 'txt'

export interface LibraryEntry {
  id: string
  label: string | null
  job_id: string | null
  job_exists: boolean
  job_title: string
  job_company: string
  version_number: number
  status: 'draft' | 'approved' | 'superseded'
  created_at: string
  approved_at: string | null
  parent_version_id: string | null
  blueprint_id: string | null
  blueprint_name: string | null
  selection_id: string | null
  selection_revision: number | null
  application_id: string | null
  application_status: string | null
  submitted_with_this: boolean
  formats: ArtifactFormat[]
  artifact_count: number
}

export interface Artifact {
  id: string
  resume_version_id: string
  format: ArtifactFormat
  content_sha256: string
  template_id: string
  template_version: number
  renderer_version: number
  file_name: string
  content_type: string
  byte_size: number
  sha256: string
  storage_backend: 'database' | 'filesystem' | 'object'
  provenance: { version_status?: string; version_number?: number; blueprint_id?: string | null; selection_id?: string | null; selection_revision?: number | null }
  created_at: string
}

export interface LibraryDetail { entry: LibraryEntry; artifacts: Artifact[]; history: LibraryEntry[] }

export interface LibraryFilters {
  q?: string
  company?: string
  title?: string
  from?: string
  to?: string
  application_status?: string
  format?: ArtifactFormat | ''
  submitted?: boolean
}

async function call<T>(path: string, options?: RequestInit): Promise<T> {
  const response = await authFetch(`${API}${path}`, {
    ...options,
    headers: { ...(options?.body ? { 'Content-Type': 'application/json' } : {}), ...options?.headers },
  })
  if (!response.ok) {
    let message = `Request failed (${response.status})`
    try { const d = await response.json(); message = d.message || d.error || message } catch { /* keep status */ }
    throw new Error(message)
  }
  return (response.status === 204 ? undefined : response.json()) as Promise<T>
}

export function listLibrary(f: LibraryFilters = {}): Promise<LibraryEntry[]> {
  const p = new URLSearchParams()
  for (const [k, v] of Object.entries(f)) {
    if (v !== undefined && v !== '' && v !== false) p.set(k, String(v))
  }
  const qs = p.toString()
  return call<LibraryEntry[]>(`/resume/library${qs ? `?${qs}` : ''}`)
}
export const getLibraryEntry = (id: string) => call<LibraryDetail>(`/resume/library/${id}`)
export const setLabel = (id: string, label: string) => call<void>(`/resume/library/${id}/label`, { method: 'PUT', body: JSON.stringify({ label }) })
/** Save (or return the already saved) file for a format. */
export const ensureArtifact = (versionId: string, format: ArtifactFormat, rerender = false) =>
  call<Artifact>(`/resume/versions/${versionId}/artifacts`, { method: 'POST', body: JSON.stringify({ format, rerender }) })

async function fetchArtifact(id: string, inline: boolean): Promise<Response> {
  const response = await authFetch(`${API}/resume/artifacts/${id}${inline ? '?disposition=inline' : ''}`)
  if (!response.ok) {
    let message = `Download failed (${response.status})`
    try { message = (await response.json()).message || message } catch { /* keep status */ }
    throw new Error(message)
  }
  return response
}

/** The saved HTML rendering as text (shown in a sandboxed frame). */
export async function artifactText(id: string): Promise<string> {
  return (await fetchArtifact(id, true)).text()
}

/** Download the saved bytes exactly as stored. */
export async function downloadArtifact(a: Artifact): Promise<void> {
  const blob = await (await fetchArtifact(a.id, false)).blob()
  const url = URL.createObjectURL(blob)
  const link = document.createElement('a')
  link.href = url
  link.download = a.file_name
  document.body.appendChild(link)
  link.click()
  link.remove()
  setTimeout(() => URL.revokeObjectURL(url), 60_000)
}
