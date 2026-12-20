import { API_BASE as API, authFetch } from './config'

/** Career Library API (`/api/v1/library`). Tracks, tags and evidence links
 *  reference existing career records; they never copy them. */

export type AssetType = 'experience' | 'project' | 'skill' | 'education' | 'certification' | 'contribution' | 'evidence' | 'track'
export type TagCategory = 'technical_skill' | 'responsibility' | 'domain' | 'capability' | 'work_type' | 'relevance' | 'preference' | 'other'

export interface AssetSummary {
  asset_type: Exclude<AssetType, 'contribution' | 'track'>; id: string; title: string; subtitle?: string | null
  start_date?: string | null; end_date?: string | null; is_current?: boolean | null; detail?: string | null
}
export interface Contribution {
  id: string; experience_id?: string | null; project_id?: string | null
  kind: 'responsibility' | 'achievement' | 'contribution'; text: string
  source: 'manual' | 'profile' | 'import' | 'migrated'; source_import_id?: string | null
  display_order: number; archived_at?: string | null; created_at: string; updated_at: string
}
export interface Track { id: string; name: string; description?: string | null; is_default: boolean; display_order: number; archived_at?: string | null; created_at: string }
export interface Tag { id: string; category: TagCategory; name: string; usage: number }
export interface Link { target_id: string; asset_type: AssetType; asset_id: string; relevance?: 'primary' | 'secondary' | null }
export interface Variant {
  id: string; contribution_id: string; angle: string; text: string; origin: 'user' | 'ai'
  status: 'draft' | 'approved' | 'rejected'; track_id?: string | null; model?: string | null
  review_notes: string[]; approved_at?: string | null; created_at: string; updated_at: string
}
export interface Library {
  assets: AssetSummary[]; contributions: Contribution[]; tracks: Track[]; tags: Tag[]
  tag_links: Link[]; track_items: Link[]; evidence_links: Link[]; variants: Variant[]
  suggested_tracks: string[]; tag_categories: TagCategory[]
}

async function request<T>(path: string, options?: RequestInit): Promise<T> {
  const response = await authFetch(`${API}${path}`, {
    ...options,
    headers: { ...(options?.body ? { 'Content-Type': 'application/json' } : {}), ...options?.headers },
  })
  if (!response.ok) {
    let message = `Request failed (${response.status})`
    try { const d = await response.json(); message = d.message || d.error || message } catch { /* keep status */ }
    throw new Error(message)
  }
  return (response.status === 204 ? undefined : await response.json()) as T
}
const send = <T>(method: string, path: string, body?: unknown) =>
  request<T>(path, { method, body: body === undefined ? undefined : JSON.stringify(body) })

export const getLibrary = () => request<Library>('/library')

export const createContribution = (b: { experience_id?: string; project_id?: string; kind?: Contribution['kind']; text: string }) =>
  send<Contribution>('POST', '/library/contributions', b)
export const updateContribution = (id: string, b: { kind?: Contribution['kind']; text?: string; display_order?: number; archived?: boolean }) =>
  send<Contribution>('PUT', `/library/contributions/${id}`, b)
export const deleteContribution = (id: string) => send<void>('DELETE', `/library/contributions/${id}`)

export const createTrack = (b: { name: string; description?: string; is_default?: boolean }) => send<Track>('POST', '/library/tracks', b)
export const updateTrack = (id: string, b: { name?: string; description?: string; is_default?: boolean; archived?: boolean }) =>
  send<Track>('PUT', `/library/tracks/${id}`, b)
export const deleteTrack = (id: string) => send<void>('DELETE', `/library/tracks/${id}`)
export const setTrackItem = (track: string, type: AssetType, asset: string, relevance: 'primary' | 'secondary' = 'primary') =>
  send<void>('PUT', `/library/tracks/${track}/items/${type}/${asset}`, { relevance })
export const removeTrackItem = (track: string, type: AssetType, asset: string) =>
  send<void>('DELETE', `/library/tracks/${track}/items/${type}/${asset}`)

export const createTag = (b: { category: TagCategory; name: string }) => send<Tag>('POST', '/library/tags', b)
export const updateTag = (id: string, b: { category?: TagCategory; name?: string }) => send<Tag>('PUT', `/library/tags/${id}`, b)
export const deleteTag = (id: string) => send<void>('DELETE', `/library/tags/${id}`)
export const linkTag = (tag: string, type: AssetType, asset: string) => send<void>('PUT', `/library/tags/${tag}/links/${type}/${asset}`)
export const unlinkTag = (tag: string, type: AssetType, asset: string) => send<void>('DELETE', `/library/tags/${tag}/links/${type}/${asset}`)

export const linkEvidence = (evidence: string, type: AssetType, asset: string) => send<void>('PUT', `/library/evidence/${evidence}/links/${type}/${asset}`)
export const unlinkEvidence = (evidence: string, type: AssetType, asset: string) => send<void>('DELETE', `/library/evidence/${evidence}/links/${type}/${asset}`)

export const createVariant = (contribution: string, b: { angle: string; text: string; track_id?: string; approve?: boolean }) =>
  send<Variant>('POST', `/library/contributions/${contribution}/variants`, b)
export const draftVariant = (contribution: string, b: { angle: string; track_id?: string }) =>
  send<Variant>('POST', `/library/contributions/${contribution}/variants/draft`, b)
export const updateVariant = (id: string, b: { angle?: string; text?: string; track_id?: string }) => send<Variant>('PUT', `/library/variants/${id}`, b)
export const approveVariant = (id: string) => send<Variant>('POST', `/library/variants/${id}/approve`)
export const rejectVariant = (id: string) => send<Variant>('POST', `/library/variants/${id}/reject`)
export const deleteVariant = (id: string) => send<void>('DELETE', `/library/variants/${id}`)

export const TAG_CATEGORY_LABEL: Record<TagCategory, string> = {
  technical_skill: 'Technical skill', responsibility: 'Responsibility', domain: 'Domain', capability: 'Capability',
  work_type: 'Work type', relevance: 'Relevance', preference: 'Preference', other: 'Other',
}
