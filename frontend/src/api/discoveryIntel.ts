import { API_BASE as API, authFetch } from './config'
import type { Region } from './jobs'

/** India / Global scope settings, possible duplicates and Discovery
 *  Intelligence (docs/discovery/DISCOVERY_INTELLIGENCE.md). */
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

export interface ScopeSource { id: string; name: string; india: boolean; global: boolean; access: string; ready: boolean }
export interface ScopesView {
  scopes: Array<'india' | 'global' | 'all'>
  sources: ScopeSource[]
  settings: Array<{ scope: 'india' | 'global'; enabled_sources: string[] | null }>
}
export const getScopes = () => call<ScopesView>('/discovery/scopes')
export const saveScope = (scope: 'india' | 'global', enabled_sources: string[] | null) =>
  call<ScopesView>(`/discovery/scopes/${scope}`, { method: 'PUT', body: JSON.stringify({ enabled_sources }) })

export interface JobBrief {
  id: string; title: string; company: string; location: string | null; source: string; job_url: string | null
  region: Region | null; first_seen_at: string | null; description_preview: string; duplicate_of: string | null; source_count: number
}
export interface DuplicateCandidate {
  id: string; score: number; reasons: string[]; status: 'pending' | 'confirmed' | 'dismissed'; rules_version: number
  created_at: string; decided_at: string | null; job: JobBrief; other: JobBrief
}
export const listDuplicates = (status: 'pending' | 'confirmed' | 'dismissed' | 'all' = 'pending') =>
  call<DuplicateCandidate[]>(`/jobs/duplicates?status=${status}`)
export const decideDuplicate = (id: string, decision: { decision: 'confirm'; keep: string } | { decision: 'dismiss' } | { decision: 'reopen' }) =>
  call<void>(`/jobs/duplicates/${id}`, { method: 'POST', body: JSON.stringify(decision) })

export interface RunMetrics {
  id: string; started_at: string; completed_at: string | null; duration_seconds: number | null; scope: string | null
  trigger: string; profile_name: string | null; status: string; discovered: number; inserted: number; unchanged: number
  updated: number; duplicates: number; rejected: number; skipped: number; failed: number; error: string | null
  metrics_version: number | null; duplicate_candidates: number | null; expired: number | null; outside_scope: number | null
  rejected_reasons: Record<string, number> | null; region_counts: Record<string, number> | null
  failed_sources: Array<{ source: string; error: string | null }>
}
export interface SourceMetrics {
  source: string; runs: number; ok_runs: number; failed_runs: number; last_success_at: string | null; last_failure_at: string | null
  fetched: number | null; valid: number | null; rejected: number | null; inserted: number | null; updated: number | null
  unchanged: number | null; duplicates: number | null; avg_duration_ms: number | null; measured_runs: number
  missing_description: number | null; last_error: string | null; extraction_success_rate: number | null
  duplicate_rate: number | null; regions: Record<string, number>; health: 'healthy' | 'degraded' | 'failing' | 'idle'
}
export interface RegionMetrics { region: string; saved_in_range: number | null; jobs_now: number; strong_or_good_fit: number; applications: number }
export interface IntelOverview {
  from: string; to: string; scope: string; runs: RunMetrics[]; sources: SourceMetrics[]; regions: RegionMetrics[]
  measured_runs: number; total_runs: number
  totals: {
    discovered: number; inserted: number; unchanged: number; updated: number; duplicates: number; rejected: number; skipped: number
    duplicate_candidates: number | null; expired: number | null; outside_scope: number | null
    rejected_reasons: Record<string, number>; avg_duration_seconds: number | null
  }
}
export interface IntelQuery { from?: string; to?: string; scope?: string; source?: string }
export function getIntelligence(q: IntelQuery = {}): Promise<IntelOverview> {
  const p = new URLSearchParams()
  for (const [k, v] of Object.entries(q)) if (v) p.set(k, v)
  const qs = p.toString()
  return call<IntelOverview>(`/discovery/intelligence${qs ? `?${qs}` : ''}`)
}

export interface ProviderStatus {
  provider: string; available: boolean; enabled_setting: boolean | null; daily_limit: number; monthly_limit: number | null
  per_run_limit: number | null; requests_today: number; requests_this_month: number; budget_exhausted: boolean
  configured_price_per_1000_usd: number | null; estimated_cost_this_month_usd: number | null
}
export interface IntelAdmin {
  providers: ProviderStatus[]
  history: Array<{ provider: string; month: string; requests: number; results: number; rate_limited: number; errors: number; last_success_at: string | null }>
  registry: Array<{ kind: string; status: string; count: number }>
  failing_targets: Array<{ kind: string; source: string; identifier: string; status: string; consecutive_failures: number; last_attempt_at: string | null; last_error: string | null }>
}
export const getIntelligenceAdmin = () => call<IntelAdmin>('/discovery/intelligence/admin')
export const checkSearxng = () => call<{ ok: boolean; results: number | null; error: string | null }>('/discovery/providers/searxng/health', { method: 'POST' })
