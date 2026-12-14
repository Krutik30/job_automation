import { request, type Job } from './jobs'

/** Source catalog (GET /sources/catalog): integrated and evaluated sources. */
export type Integration = 'integrated' | 'partner_only' | 'manual_link' | 'pending' | 'credentials_required' | 'partial' | 'unsupported'
export type SourceKind = 'feed' | 'company_board' | 'job_site' | 'discovery'

export interface SourceSync {
  source: string
  enabled: boolean
  last_attempt_at?: string | null
  last_success_at?: string | null
  last_fetched?: number | null
  last_error?: string | null
  last_error_at?: string | null
  consecutive_failures: number
}

export interface CatalogSource {
  id: string
  name: string
  kind: SourceKind
  integration: Integration
  /** global_remote | global | india */
  region: string
  homepage: string
  source_filters: string[]
  fields: string[]
  limitations: string[]
  access_note: string
  reference_url?: string | null
  enabled: boolean
  filters_applied_locally: string[]
  board_hint?: string | null
  sync?: SourceSync | null
}

export interface ImportBoardResult {
  source: string
  board: string
  fetched: number
  imported: number
  duplicates: number
  updated: number
  unchanged: number
  rejected: number
  skipped: number
  missing_from_board: number
  jobs: Job[]
}

export const getSourceCatalog = () => request<CatalogSource[]>('/sources/catalog')

export const setSourceEnabled = (id: string, enabled: boolean) =>
  request<CatalogSource>(`/sources/${encodeURIComponent(id)}/settings`, { method: 'PUT', body: JSON.stringify({ enabled }) })

/** Import one company's careers board (Greenhouse, Lever, Ashby, Recruitee, Workable). */
export const importBoard = (source: string, board: string, keywords: string, location: string) =>
  request<ImportBoardResult>('/jobs/import', { method: 'POST', body: JSON.stringify({ source, board, keywords, location }) })
