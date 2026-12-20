import { API_BASE as API, authFetch } from './config'
import type { JdProfile } from './resume'

/** Resume Blueprints (`/api/v1/blueprints`) and job-specific career
 *  selections (`/api/v1/jobs/{id}/selection`). Blueprints are defaults;
 *  a job's selection can override every one of them. */

export type SectionKey = 'summary' | 'skills' | 'experience' | 'projects' | 'education' | 'certifications'
export const SECTION_KEYS: SectionKey[] = ['summary', 'skills', 'experience', 'projects', 'education', 'certifications']
export const SECTION_LABEL: Record<SectionKey, string> = {
  summary: 'Professional summary', skills: 'Technical skills', experience: 'Professional experience',
  projects: 'Selected projects', education: 'Education', certifications: 'Certifications',
}

export interface CompositionSettings {
  section_order: SectionKey[]
  max_experiences: number
  max_bullets_per_experience: number
  max_projects: number
  max_skills: number
  target_pages: number
  preferred_angle?: string | null
  use_approved_variants: boolean
  ai_tailoring: boolean
}
export const DEFAULT_SETTINGS: CompositionSettings = {
  section_order: [...SECTION_KEYS], max_experiences: 6, max_bullets_per_experience: 5, max_projects: 3,
  max_skills: 25, target_pages: 2, preferred_angle: null, use_approved_variants: true, ai_tailoring: true,
}

export type BlueprintAssetType = 'experience' | 'project' | 'skill' | 'education' | 'certification' | 'contribution' | 'tag'
export interface BlueprintItem { asset_type: BlueprintAssetType; asset_id: string; preference: 'prefer' | 'exclude' }
export interface Blueprint extends CompositionSettings {
  id: string; name: string; description?: string | null; track_id?: string | null
  is_default: boolean; archived_at?: string | null; created_at: string; updated_at: string; items: BlueprintItem[]
}
export interface BlueprintInput extends CompositionSettings {
  name: string; description?: string | null; track_id?: string | null; is_default: boolean; archived: boolean; items: BlueprintItem[]
}

export interface Reason { kind: string; text: string; points: number }
export interface SupportRef { asset_type: string; asset_id: string; label: string; via: 'record' | 'evidence' | 'skill' | 'tag' }
export interface Requirement {
  key: string
  kind: 'skill' | 'tool' | 'responsibility' | 'domain' | 'qualification' | 'experience'
  importance: 'required' | 'preferred'
  text: string
  support: 'strong' | 'partial' | 'missing'
  learning: boolean
  supported_by: SupportRef[]
  explanation: string
}
export type SelectableType = 'experience' | 'contribution' | 'project' | 'skill' | 'education' | 'certification'
export interface SelectionItem {
  asset_type: SelectableType; asset_id: string
  parent_type?: 'experience' | 'project' | null; parent_id?: string | null
  label: string; detail?: string | null; text?: string | null
  included: boolean; recommended: boolean; origin: 'recommended' | 'blueprint' | 'user'; user_override: boolean
  variant_id?: string | null; wording: 'original' | 'approved_variant'
  variants: Array<{ id: string; angle: string; text: string }>
  position: number; score: number; reasons: Reason[]; requirement_keys: string[]
  options: { include_description?: boolean }
  evidence: Array<{ id: string; title: string }>; tags: string[]; available: boolean; learning: boolean
}
export interface MatchSummary {
  required_total: number; required_strong: number; required_partial: number; required_missing: number
  preferred_total: number; preferred_supported: number; supported_total: number; covered_by_selection: number
  do_not_claim: string[]
}
export interface SelectionView {
  id: string; job_id: string; job_title: string; job_company: string
  blueprint_id?: string | null; blueprint_name?: string | null; track_id?: string | null
  revision: number; settings: CompositionSettings; jd_analysis?: JdProfile | null
  requirements: Requirement[]; items: SelectionItem[]; summary: MatchSummary
  job_fit?: { fit_score?: number | null; fit_label: string } | null
  blueprint_hint?: { id: string; name: string; reason: string } | null
  profile_changed: boolean; analyzed_at?: string | null; updated_at: string; warnings: string[]
  /** Semantically related records for requirements without strong support (hints, never proof). */
  semantic_evidence?: Array<{ requirement_key: string; entity_type: 'contribution' | 'project'; entity_id: string; similarity: number; note: string }>
}
export interface ItemChoice {
  asset_type: SelectableType; asset_id: string; included: boolean; variant_id?: string | null; position: number
  options?: { include_description?: boolean }
}
export interface AnalyzeInput {
  /** Omit to keep the current blueprint; `null` for none. */
  blueprint_id?: string | null
  /** Omit to keep the current track; `null` for none. */
  track_id?: string | null
  settings?: CompositionSettings
  reanalyze_jd?: boolean
  reset_choices?: boolean
}

/** Resume Readiness of a generated version (separate from Job Fit). */
export interface Readiness {
  score: number
  parts: Array<{ name: string; score: number; weight: number; detail: string }>
  not_shown: string[]
  estimated_pages: number
}

class HttpError extends Error {
  readonly status: number
  constructor(message: string, status: number) {
    super(message)
    this.status = status
  }
}

async function request<T>(path: string, options?: RequestInit): Promise<T> {
  const response = await authFetch(`${API}${path}`, {
    ...options,
    headers: { ...(options?.body ? { 'Content-Type': 'application/json' } : {}), ...options?.headers },
  })
  if (!response.ok) {
    let message = `Request failed (${response.status})`
    try { const d = await response.json(); message = d.message || d.error || message } catch { /* keep status */ }
    throw new HttpError(message, response.status)
  }
  return (response.status === 204 ? undefined : await response.json()) as T
}
const send = <T>(method: string, path: string, body?: unknown) =>
  request<T>(path, { method, body: body === undefined ? undefined : JSON.stringify(body) })

export const listBlueprints = () => request<Blueprint[]>('/blueprints')
export const createBlueprint = (b: BlueprintInput) => send<Blueprint>('POST', '/blueprints', b)
export const updateBlueprint = (id: string, b: BlueprintInput) => send<Blueprint>('PUT', `/blueprints/${id}`, b)
export const duplicateBlueprint = (id: string) => send<Blueprint>('POST', `/blueprints/${id}/duplicate`)
export const deleteBlueprint = (id: string) => send<void>('DELETE', `/blueprints/${id}`)

/** The job's saved selection, or null when it was never analysed. */
export async function getSelection(jobId: string): Promise<SelectionView | null> {
  try {
    return await request<SelectionView>(`/jobs/${jobId}/selection`)
  } catch (e) {
    if (e instanceof HttpError && e.status === 404) return null
    throw e
  }
}
export const analyzeSelection = (jobId: string, b: AnalyzeInput = {}) => send<SelectionView>('POST', `/jobs/${jobId}/selection/analyze`, b)
export const saveSelection = (jobId: string, b: { revision: number; settings?: CompositionSettings; items: ItemChoice[] }) =>
  send<SelectionView>('PUT', `/jobs/${jobId}/selection`, b)
export const restoreSelection = (jobId: string) => send<SelectionView>('POST', `/jobs/${jobId}/selection/restore`)

/** Blueprint → editable input (settings, preferences). */
export function blueprintInput(b: Blueprint): BlueprintInput {
  return {
    name: b.name, description: b.description ?? null, track_id: b.track_id ?? null, is_default: b.is_default,
    archived: !!b.archived_at, items: b.items, section_order: b.section_order, max_experiences: b.max_experiences,
    max_bullets_per_experience: b.max_bullets_per_experience, max_projects: b.max_projects, max_skills: b.max_skills,
    target_pages: b.target_pages, preferred_angle: b.preferred_angle ?? null, use_approved_variants: b.use_approved_variants,
    ai_tailoring: b.ai_tailoring,
  }
}
