import { request, type FitAnalysis, type JdAnalysis } from './jobs'

export type ApplicationStatus = 'preparing' | 'ready_for_review' | 'approved' | 'applying' | 'submitted' | 'withdrawn'

export interface Application {
  id: string
  job_id?: string | null
  job_title: string
  job_company: string
  status: ApplicationStatus
  origin: 'interest' | 'prepare'
  resume_version_id?: string | null
  cover_letter?: string | null
  prepare_error?: string | null
  notes?: string | null
  approved_at?: string | null
  opened_apply_at?: string | null
  submitted_at?: string | null
  withdrawn_at?: string | null
  created_at: string
  updated_at: string
}

export interface ApplicationPackage {
  application: Application
  job: {
    id: string; title: string; company: string; location?: string | null; work_arrangement?: string; employment_type?: string | null
    salary_text?: string | null; source?: string; job_url?: string | null; apply_url?: string | null; posted_at?: string | null
    description?: string; status: string; analysis_status: string
  }
  analysis?: { method: string; fit_score?: number | null; fit_label: string; jd_analysis: JdAnalysis; fit_analysis: FitAnalysis; updated_at: string } | null
  resume?: { id: string; status: string; version_number: number; approval_blockers: string[]; warnings: string[]; updated_at: string } | null
  apply_url?: string | null
  required_info: {
    contact?: Record<string, string> | null
    eligibility?: Record<string, unknown>
    questions_to_prepare?: string[] | null
  }
  blockers: string[]
}

export const listApplications = () => request<Application[]>('/applications')
export const prepareApplication = (jobId: string) => request<Application>('/applications', { method: 'POST', body: JSON.stringify({ job_id: jobId }) })
export const getApplicationPackage = (id: string) => request<ApplicationPackage>(`/applications/${id}`)
export const saveApplication = (id: string, cover_letter: string, notes?: string) =>
  request<Application>(`/applications/${id}`, { method: 'PUT', body: JSON.stringify({ cover_letter, notes }) })
export const approveApplication = (id: string) => request<Application>(`/applications/${id}/approve`, { method: 'POST' })
export const openApplicationPage = (id: string) => request<{ application: Application; apply_url: string }>(`/applications/${id}/open`, { method: 'POST' })
export const markSubmitted = (id: string) => request<Application>(`/applications/${id}/submitted`, { method: 'POST' })
export const withdrawApplication = (id: string) => request<Application>(`/applications/${id}/withdraw`, { method: 'POST' })

export const APPLICATION_STATUS_LABEL: Record<ApplicationStatus, string> = {
  preparing: 'Preparing',
  ready_for_review: 'Ready for your review',
  approved: 'Approved — ready to apply',
  applying: 'Application page opened',
  submitted: 'Submitted (confirmed by you)',
  withdrawn: 'Withdrawn',
}
