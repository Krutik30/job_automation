import { request } from './jobs'

export interface SystemInfo {
  deployment: string
  environment: string
  version: string
  database: { label: string; name: string; database_id?: string | null; location: 'local' | 'remote'; latest_migration?: number | null }
  ai_execution: 'direct' | 'workers'
  ai_policy: string
  ai_available: boolean
  ollama_model?: string | null
  workers: Array<{ id: string; kind: 'cloud' | 'local'; online: boolean; enabled: boolean; models: string[] }>
  /** Hard switch on the server (AI_EXECUTION_ENABLED / deployment profile). */
  ai_execution_enabled: boolean
  /** Online provider kill switch (ONLINE_AI_ENABLED). */
  online_ai_enabled: boolean
  deployment_profile: { id: ProfileId | null; label: string; summary: string }
  intelligence_mode?: 'rules_only' | 'hybrid' | 'ai_enhanced'
  configured_intelligence_mode?: 'rules_only' | 'hybrid' | 'ai_enhanced'
}

export type ProfileId = 'local_development' | 'cloud_lightweight' | 'cloud_external_ai' | 'portable_compute'

export const getSystemInfo = () => request<SystemInfo>('/system')

/** A value read from the running server (not configuration). */
export interface Measured<T> { value: T; source: 'measured' }

/** `GET /system/diagnostics` — administrators only. */
export interface Diagnostics {
  checked_at: string
  version: string
  tokio_worker_threads: string | null
  profile: {
    id: ProfileId | null
    label: string
    summary: string
    invalid_value: string | null
    ai_execution_enabled: boolean
    ai_execution_source: 'environment' | 'profile' | 'default'
    database_max_connections: number
    discovery_max_concurrent_sources: number
  }
  database: {
    connected: Measured<boolean>
    round_trip_ms: Measured<number> | null
    pool_open: Measured<number>
    pool_idle: Measured<number>
    size_bytes: Measured<number> | null
    latest_migration: number | null
  }
  ai: {
    execution_enabled: boolean
    execution_source: string
    mode: 'direct' | 'workers'
    ai_enabled_setting: boolean
    ollama_model_configured: boolean
    online_kill_switch: boolean
    online_providers_ready: string[]
    available_now: Measured<boolean>
    workers_online: Measured<number>
    tasks_pending: Measured<number>
  }
  scheduler: {
    discovery_enabled: boolean
    discovery_times_ist: string[]
    leader: Measured<boolean>
    last_cycle_status: string | null
    last_cycle_started_at: string | null
    last_cycle_completed_at: string | null
    searches_running: Measured<number>
    analyses_waiting: Measured<number>
  }
  storage: { backend: string; problem: string | null; writable: Measured<boolean> | null }
  memory: {
    process_rss_bytes: Measured<number> | null
    host_total_bytes: Measured<number> | null
    host_available_bytes: Measured<number> | null
    swap_total_bytes: Measured<number> | null
    swap_free_bytes: Measured<number> | null
    note: string
  }
}

export const getDiagnostics = () => request<Diagnostics>('/system/diagnostics')

export const POLICY_LABEL: Record<string, string> = {
  local_only: 'Local Ollama only',
  cloud_only: 'Oracle Cloud Ollama only',
  any_available: 'Automatic (any available worker)',
  local_preferred: 'Local preferred, cloud fallback',
  cloud_preferred: 'Cloud preferred, local fallback',
}

/** `GET /system/vectors` — embedding and vector-index availability. */
export interface VectorStatus {
  state: 'semantic' | 'deterministic' | 'waiting_for_indexing' | 'missing_model' | 'storage_unavailable' | 'embeddings_disabled'
  explanation: string
  storage: string
  pgvector_installed: boolean
  embedding_execution: string
  provider: string | null
  model: string | null
  dimensions: number | null
  indexed: number
  pending_or_failed: number
  failed: number
  last_indexed_at: string | null
  semantic_search_available: boolean
}
export const getVectorStatus = () => request<VectorStatus>('/system/vectors')

export interface SemanticItem { entity_type: 'job' | 'contribution' | 'project'; id: string; title: string; snippet: string; similarity: number | null; why: string }
export interface SemanticResults { mode: 'semantic' | 'deterministic'; reason: string; items: SemanticItem[] }
export function semanticSearch(q: string, types: string[], scope?: string): Promise<SemanticResults> {
  const p = new URLSearchParams({ q, types: types.join(',') })
  if (scope) p.set('scope', scope)
  return request<SemanticResults>(`/search/semantic?${p.toString()}`)
}
