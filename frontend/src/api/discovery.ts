import { request, type Job, type InboxView } from './jobs'

export interface DiscoveryCycle {
  id: string
  trigger: 'scheduled' | 'startup_catch_up' | 'manual' | 'retry'
  scheduled_for?: string | null
  status: 'running' | 'completed' | 'partial' | 'failed'
  started_at: string
  completed_at?: string | null
  sources: string[]
  profiles_total: number
  profiles_completed: number
  new_jobs: number
  updated_jobs: number
  failed_sources: string[]
  source_errors: Array<{ source: string; error: string }>
  error?: string | null
}

export interface ProviderStatus {
  id: string
  name: string
  status: 'live' | 'configured' | 'failing' | 'credentials_required' | 'disabled'
  last_success_at?: string | null
  last_error?: string | null
  /** Environment variable names to set in backend/.env (never values). */
  required_env: string[]
}

export interface DiscoveryStatus {
  enabled: boolean
  timezone: string
  schedule: string[]
  running?: DiscoveryCycle | null
  last?: DiscoveryCycle | null
  last_success_at?: string | null
  next_scheduled_at?: string | null
  providers: ProviderStatus[]
}

export const getDiscoveryStatus = () => request<DiscoveryStatus>('/discovery/status')
export const runDiscovery = () => request<{ started: boolean; message: string }>('/discovery/run', { method: 'POST' })
export const retryDiscovery = () => request<{ started: boolean; message: string }>('/discovery/retry', { method: 'POST' })

export type JobSort = 'match' | 'newest' | 'posted' | 'discovered' | 'company'
export type PostedWithin = 1 | 3 | 7 | 14 | 30

export interface JobQuery {
  sort?: JobSort
  view?: InboxView
  status?: string
  searchProfileId?: string
  postedWithinDays?: PostedWithin
  limit?: number
  offset?: number
  /** india | global | all (all = every job, including unknown locations). */
  scope?: 'india' | 'global' | 'all'
  region?: string
  includeDuplicates?: boolean
}

/** `GET /jobs` with ranking and freshness options (all jobs by default). */
export function searchJobs(q: JobQuery = {}) {
  const params = new URLSearchParams()
  params.set('limit', String(q.limit ?? 200))
  if (q.offset) params.set('offset', String(q.offset))
  params.set('sort', q.sort ?? 'match')
  if (q.view && q.view !== 'all') params.set('view', q.view)
  if (q.status) params.set('status', q.status)
  if (q.searchProfileId) params.set('search_profile_id', q.searchProfileId)
  if (q.postedWithinDays) params.set('posted_within_days', String(q.postedWithinDays))
  if (q.scope && q.scope !== 'all') params.set('scope', q.scope)
  if (q.region) params.set('region', q.region)
  if (q.includeDuplicates) params.set('include_duplicates', 'true')
  return request<Job[]>(`/jobs?${params.toString()}`)
}

// --- Discovery dashboard (GET /discovery/dashboard) -------------------------

export interface DiscoveryLayer {
  id: 'web_search' | 'ats_boards' | 'career_pages'
  name: string
  active: boolean
  detail: string
}
export interface ProviderUsage {
  provider: string
  requests_today: number
  daily_limit: number
  results_today: number
  rate_limited_today: number
  errors_today: number
  last_error?: string | null
  last_success_at?: string | null
}
export interface RegistrySummary {
  kind: 'ats_board' | 'career_site'
  source: string
  total: number
  active: number
  empty: number
  failing: number
  blocked: number
  discovered_24h: number
  last_success_at?: string | null
}
export interface SourceTotals {
  source: string
  name: string
  runs: number
  failed_runs: number
  fetched: number
  valid: number
  accepted: number
  inserted: number
  duplicates: number
  rejected: number
  failed: number
  last_success_at?: string | null
  last_error?: string | null
  discovery: Partial<Record<
    'queries' | 'search_results' | 'boards_discovered' | 'sites_discovered' | 'boards_synced' | 'sites_crawled' |
    'pages_inspected' | 'restricted_skipped' | 'robots_blocked' | 'extraction_failures' | 'low_confidence' |
    'expired' | 'rate_limited', number
  >> & { quota_exhausted?: boolean }
}
export interface DiscoveryDashboard {
  layers: DiscoveryLayer[]
  providers: ProviderUsage[]
  registry: RegistrySummary[]
  runs_considered: number
  sources: SourceTotals[]
  unique_jobs: Array<{ source: string; jobs: number; seen_7d: number }>
  profiles: Array<{ profile_id: string; name: string; matched_jobs: number; sources: number }>
  analysis_queued: number
  expired_jobs: number
  low_confidence_jobs: number
}

export const getDiscoveryDashboard = () => request<DiscoveryDashboard>('/discovery/dashboard')
