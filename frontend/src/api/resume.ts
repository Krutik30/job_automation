import { API_BASE as API, authFetch } from './config'
import type { CompositionSettings, Readiness, Requirement } from './composition'

export type ClaimStatus = 'verified' | 'rewritten' | 'needs_confirmation' | 'user_confirmed' | 'unsupported'
export type Decision = 'pending' | 'accepted' | 'rejected'
export type Section = 'headline' | 'summary' | 'skills' | 'experience' | 'projects' | 'education' | 'certifications'

export interface EvidenceLink { kind: string; id: string; label: string; excerpt?: string | null }
export interface Claim {
  id: string; text: string; original_text?: string | null; suggested_text?: string | null
  evidence: EvidenceLink[]; status: ClaimStatus; issues: string[]; included: boolean; origin: string; decision: Decision
}
export interface SkillItem { name: string; source_kind: string; source_id: string; matches_jd: boolean; included: boolean }
export interface SkillGroup { category: string; skills: SkillItem[] }
export interface ExperienceEntry {
  record_id: string; title: string; company: string; location?: string | null; employment_type?: string | null
  start_date?: string | null; end_date?: string | null; is_current: boolean; included: boolean; relevance: number; bullets: Claim[]
}
export interface ProjectEntry {
  record_id: string; name: string; role?: string | null; technologies: string[]; url?: string | null
  included: boolean; relevance: number; bullets: Claim[]
}
export interface EducationEntry {
  record_id: string; institution: string; degree?: string | null; field_of_study?: string | null
  start_date?: string | null; end_date?: string | null; grade?: string | null; included: boolean
}
export interface CertificationEntry { record_id: string; name: string; issuer?: string | null; issue_date?: string | null; included: boolean }
export interface ResumeContent {
  header: { name: string; email?: string | null; phone?: string | null; location?: string | null; links: string[] }
  headline: Claim; summary: Claim[]; skills: SkillGroup[]; experience: ExperienceEntry[]; projects: ProjectEntry[]
  education: EducationEntry[]; certifications: CertificationEntry[]
  /** Output order of sections (empty = standard order); set from the job's career selection. */
  section_order?: string[]
}
export interface JdProfile {
  target_role: string; seniority: string; role_family: string; summary: string
  required_skills: string[]; preferred_skills: string[]; responsibilities: string[]
  required_experience?: string | null; min_years?: number | null; technologies: string[]; domain_knowledge: string[]
  keywords: string[]; expected_achievements: string[]; mandatory_qualifications: string[]; desirable_qualifications: string[]
  source: string; model?: string | null
}
export interface RankedRecord { id: string; label: string; why: string }
export interface InfoRequest { id: string; question: string; reason: string; requirement?: string | null }
export interface CareerStory {
  positioning: string; narrative: string; progression: string; specialization: string
  strongest_experiences: RankedRecord[]; relevant_projects: RankedRecord[]
  connections: Array<{ text: string; evidence_ids: string[] }>; missing_information: InfoRequest[]; source: string
}
export interface Coverage {
  items: Array<{ term: string; importance: string; in_resume: boolean; in_profile: boolean }>
  required_total: number; required_covered: number; preferred_total: number; preferred_covered: number
  score: number; missing_supported: string[]; unsupported_requirements: string[]
}
export type VersionStatus = 'generating' | 'draft' | 'approved' | 'superseded' | 'failed'
export interface ResumeVersion {
  id: string; job_id?: string | null; job_title: string; job_company: string; version_number: number
  parent_version_id?: string | null; source_import_id?: string | null; profile_hash?: string | null; profile_changed: boolean
  jd_analysis?: JdProfile | null; story?: CareerStory | null; content?: ResumeContent | null; coverage?: Coverage | null
  questions: InfoRequest[]; warnings: string[]; model?: string | null; status: VersionStatus
  progress?: string | null; error?: string | null; approval_blockers: string[]
  approved_at?: string | null; created_at: string; updated_at: string
  /** The job-specific career selection this version was composed from. */
  selection_id?: string | null; selection_revision?: number | null; blueprint_id?: string | null
  selection?: { revision: number; settings: CompositionSettings; requirements: Requirement[]; notes: string[] } | null
  /** The job's selection was saved again after this version was generated. */
  selection_changed?: boolean
  readiness?: Readiness | null
}
export interface VersionSummary {
  id: string; job_id?: string | null; job_title: string; job_company: string; version_number: number
  status: VersionStatus; model?: string | null; coverage_score?: number | null; approved_at?: string | null; created_at: string
}
export type ProposalKind = 'profile' | 'experience' | 'project' | 'skill' | 'education' | 'certification'
/** pending → added | updated | rejected (older imports have no status). */
export type ProposalStatus = 'pending' | 'added' | 'updated' | 'rejected'
export interface Proposal {
  key: string; kind: ProposalKind; label: string; data: Record<string, unknown>
  /** Existing profile record with the same identity. */
  duplicate_of?: string | null
  found_in_text: boolean
  uncertain?: boolean
  notes?: string[]
  /** Resume lines the record came from. */
  source_excerpt?: string | null
  status?: ProposalStatus
  record_id?: string | null
}
export interface ImportSummary {
  id: string; file_name?: string | null; has_file: boolean; file_size?: number | null; text_preview: string
  extraction_status: string; extraction_method?: 'ai' | 'basic' | null; created_at: string
}
export interface ImportView {
  id: string; file_name?: string | null; content_type?: string | null; has_file: boolean; file_size?: number | null
  file_deleted_at?: string | null; original_text: string; extraction_status: string
  extraction_error?: string | null; extraction_method?: 'ai' | 'basic' | null; proposals: Proposal[]; model?: string | null
  ai_configured: boolean; created_at: string
}
export interface ApplyImportRequest {
  keys: string[]
  edits?: Record<string, Record<string, unknown>>
  replace?: string[]
  confirm_replace?: boolean
  reject?: string[]
}
export interface ApplyImportResponse {
  inserted: Array<{ kind: string; label: string; id: string; action: 'created' | 'updated' }>
  skipped: string[]
  import: ImportView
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
  return response.json() as Promise<T>
}

export interface JdAnalysisResponse { job_id: string; analysis: JdProfile; warnings: string[] }

/** Analyze a job's description (Ollama, rules fallback). Nothing is stored. */
export const analyzeJobDescription = (jobId: string) =>
  request<JdAnalysisResponse>('/resume/jd-analysis', { method: 'POST', body: JSON.stringify({ job_id: jobId }) })
export const listVersions = (jobId?: string) =>
  request<VersionSummary[]>(`/resume/versions${jobId ? `?job_id=${encodeURIComponent(jobId)}` : ''}`)
export const generateResume = (jobId: string) => request<ResumeVersion>('/resume/versions', { method: 'POST', body: JSON.stringify({ job_id: jobId }) })
export const getVersion = (id: string) => request<ResumeVersion>(`/resume/versions/${id}`)
export const saveVersion = (id: string, content: ResumeContent) => request<ResumeVersion>(`/resume/versions/${id}`, { method: 'PUT', body: JSON.stringify({ content }) })
export const regenerateSection = (id: string, section: Section, recordId?: string) =>
  request<ResumeVersion>(`/resume/versions/${id}/regenerate`, { method: 'POST', body: JSON.stringify({ section, record_id: recordId ?? null }) })
export const confirmClaim = (id: string, claimId: string, note?: string) =>
  request<ResumeVersion>(`/resume/versions/${id}/claims/${encodeURIComponent(claimId)}/confirm`, { method: 'POST', body: JSON.stringify({ note: note ?? null }) })
export const approveVersion = (id: string) => request<ResumeVersion>(`/resume/versions/${id}/approve`, { method: 'POST' })
export const duplicateVersion = (id: string) => request<ResumeVersion>(`/resume/versions/${id}/duplicate`, { method: 'POST' })
export const exportUrl = (id: string, format: 'docx' | 'pdf' | 'txt', inline = false) =>
  `${API}/resume/versions/${id}/export?format=${format}${inline ? '&disposition=inline' : ''}`

/** Download (or open, for `inline`) an export with the session cookie: plain
 *  links cannot send the Authorization header to a cross-origin backend. */
export async function downloadExport(id: string, format: 'docx' | 'pdf' | 'txt', inline = false): Promise<void> {
  // Open the tab first so pop-up blockers allow it.
  const tab = inline ? window.open('about:blank', '_blank') : null
  const response = await authFetch(exportUrl(id, format, inline))
  if (!response.ok) {
    tab?.close()
    let message = `Export failed (${response.status})`
    try {
      const body = await response.json()
      message = body.message || message
    } catch {
      /* keep HTTP message */
    }
    throw new Error(message)
  }
  const blob = await response.blob()
  const url = URL.createObjectURL(blob)
  if (tab) {
    tab.location.href = url
  } else {
    const name = /filename="?([^";]+)"?/.exec(response.headers.get('content-disposition') ?? '')?.[1] ?? `resume.${format}`
    const a = document.createElement('a')
    a.href = url
    a.download = name
    document.body.appendChild(a)
    a.click()
    a.remove()
  }
  setTimeout(() => URL.revokeObjectURL(url), 60_000)
}

export const listImports = () => request<ImportSummary[]>('/resume/imports')
export const getImport = (id: string) => request<ImportView>(`/resume/imports/${id}`)
export const createImport = (data: { file_name?: string; content_type?: string; data_base64?: string; text?: string }) =>
  request<ImportView>('/resume/imports', { method: 'POST', body: JSON.stringify(data) })
/** mode: auto (AI when available, else basic rules) | ai | basic */
export const extractImport = (id: string, mode: 'auto' | 'ai' | 'basic' = 'auto') =>
  request<ImportView>(`/resume/imports/${id}/extract?mode=${mode}`, { method: 'POST' })
export const applyImport = (id: string, body: ApplyImportRequest) =>
  request<ApplyImportResponse>(`/resume/imports/${id}/apply`, { method: 'POST', body: JSON.stringify(body) })
export const deleteImport = async (id: string) => {
  const r = await authFetch(`${API}/resume/imports/${id}`, { method: 'DELETE' })
  if (!r.ok && r.status !== 404) throw new Error(`Could not delete the import (${r.status})`)
}
export const deleteImportFile = (id: string) => request<ImportView>(`/resume/imports/${id}/file`, { method: 'DELETE' })
/** Download the original uploaded file (owner only). */
export async function downloadImportFile(id: string): Promise<void> {
  const response = await authFetch(`${API}/resume/imports/${id}/file`)
  if (!response.ok) throw new Error(response.status === 404 ? 'No original file is stored for this import.' : `Download failed (${response.status})`)
  const blob = await response.blob()
  const url = URL.createObjectURL(blob)
  const name = /filename="?([^";]+)"?/.exec(response.headers.get('content-disposition') ?? '')?.[1] ?? 'resume'
  const a = document.createElement('a')
  a.href = url
  a.download = name
  document.body.appendChild(a)
  a.click()
  a.remove()
  setTimeout(() => URL.revokeObjectURL(url), 60_000)
}

/** Read a File as base64 (without the data: prefix). */
export function fileToBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => resolve(String(reader.result).split(',')[1] ?? '')
    reader.onerror = () => reject(reader.error ?? new Error('Could not read file'))
    reader.readAsDataURL(file)
  })
}

export const statusLabel: Record<ClaimStatus, string> = {
  verified: 'Verified',
  rewritten: 'Rewritten from evidence',
  needs_confirmation: 'Needs your confirmation',
  user_confirmed: 'Confirmed by you',
  unsupported: 'Unsupported — excluded',
}
