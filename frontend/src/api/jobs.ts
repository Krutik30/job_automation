
import { API_BASE as API, authFetch } from './config'
export type JobStatus='new'|'awaiting_review'|'reviewed'|'shortlisted'|'rejected'|'applied'
/** Stored lifecycle values: not_requested = not analyzed, pending = queued, running = analyzing. */
export type AnalysisStatus='not_requested'|'pending'|'running'|'completed'|'failed'
export type Freshness='new'|'active'|'possibly_expired'|'expired'|'reposted'|'closed'
export type InboxView='all'|'new'|'recent'|'reposted'|'possibly_expired'|'expired'|'high_fit'|'needs_analysis'|'analysis_failed'|'shortlisted'|'rejected'
export interface Job {
 id:string; company:string; title:string; location?:string|null; work_arrangement?:string;
 employment_type?:string|null; salary_text?:string|null; salary_min?:number|null; salary_max?:number|null;
 salary_currency?:string|null; source?:string; source_job_id?:string|null; job_url?:string|null; description?:string;
 status:JobStatus; notes?:string|null; decision_notes?:string|null; posted_at?:string|null;
 created_at?:string; updated_at?:string; fit_score?:number|null; fit_label?:string|null;
 description_preview?:string; analysis_method?:string|null; analyzed_at?:string|null;
 apply_url?:string|null; analysis_status?:AnalysisStatus; analysis_error?:string|null; analysis_model?:string|null;
 matching_skills?:string[]|null; missing_skills?:string[]|null; match_explanation?:string|null;
 // Milestone 2 (list rows)
 analysis_requested_at?:string|null; analysis_started_at?:string|null; analysis_finished_at?:string|null;
 freshness?:Freshness; freshness_reason?:string; first_seen_at?:string; last_seen_at?:string|null; last_verified_at?:string|null;
 reposted_at?:string|null; lifecycle_override?:string|null; source_count?:number; extraction_method?:string|null; extraction_confidence?:'high'|'low'|null; fit_confidence?:string|null;
 // Milestone 3 (list rows)
 expires_at?:string|null; experience_min?:number|null; experience_max?:number|null; required_skills?:string[]|null;
 profile_names?:string[]|null; match_tier?:number;
 // India / Global (region null = not classified yet) and duplicates
 region?:Region|null; country_code?:string|null; eligibility?:string|null; duplicate_of?:string|null; possible_duplicates?:number;
}
export type Region='india'|'remote_india'|'hybrid_india'|'global_remote'|'country'|'unknown'
export type DiscoveryScope='india'|'global'|'all'
export const REGION_LABEL:Record<Region,string>={india:'India',remote_india:'Remote (India)',hybrid_india:'Hybrid (India)',global_remote:'Global remote',country:'Other country',unknown:'Location unknown'}
export interface EvidenceRef { kind:string; id?:string|null; label:string }
/** Legacy (pre-Milestone 2) Ollama match result. */
export interface MatchDetails {
 provider:string; model:string; overall_score:number; skill_score:number; experience_score:number;
 role_score:number; location_score:number; location_fit:string; location_note:string;
 matching_skills:string[]; matching_evidence:Array<{skill:string; importance:string; note:string; evidence:EvidenceRef[]}>;
 missing_required_skills:string[]; missing_preferred_skills:string[];
 relevant_evidence:Array<{kind:string; id:string; label:string; why:string}>;
 concerns:string[]; explanation:string; summary:string; seniority:string;
 required_years?:number|null; candidate_years?:number|null; score_breakdown:string[]; warnings:string[];
}
export interface SkillSource { skill:string; importance:'required'|'preferred'|string; source:'rules'|'ai'|'both'|string }
export interface AiJdNotes {
 provider:string; model:string; prompt_version:string; summary:string; seniority:string; domain?:string|null;
 required_skills:string[]; preferred_skills:string[]; responsibilities:string[]; education:string[]; certifications:string[];
 required_years?:number|null; concerns:string[]; ambiguities:string[]; accepted:string[]; rejected:string[]; reused:boolean;
}
export interface JdAnalysis {
 summary?:string; required_skills?:string[]; preferred_skills?:string[]; technologies?:string[];
 experience?:{min_years?:number|null; max_years?:number|null; statements?:string[]};
 responsibilities?:string[]; qualifications?:string[]; keywords?:string[]; location?:string|null;
 work_arrangement?:string; seniority?:string; employment_type?:string|null; salary?:string|null; concerns?:string[];
 title?:string; domains?:string[]; education?:string[]; certifications?:string[]; ambiguities?:string[];
 method?:'rules'|'ai_assisted'|string; skill_sources?:SkillSource[]; ai?:AiJdNotes|null;
}
export type ComponentStatus='match'|'partial'|'does_not_match'|'not_evidenced'|'not_assessed'
export interface FitItem { text:string; status:string; matched_terms:string[]; evidence:EvidenceRef[] }
export interface FitComponent { key:string; label:string; weight:number; score?:number|null; status:ComponentStatus|string; detail:string; evidence:EvidenceRef[]; items:FitItem[] }
export type SkillStatus='demonstrated'|'partial'|'learning'|'not_evidenced'
export interface SkillAssessment { skill:string; importance:string; status:SkillStatus|string; credit:number; note:string; evidence:EvidenceRef[]; related:string[] }
export interface FitAnalysis {
 score?:number|null; label?:string; summary?:string; reasoning?:string[]; weaknesses?:string[]; questions?:string[];
 candidate_years?:number|null; candidate_seniority?:string|null;
 relevant_experience?:Array<{kind:string; id?:string|null; label:string; why:string; matched_terms?:string[]}>;
 method?:string; components?:FitComponent[]; skills?:SkillAssessment[]; assessed_weight?:number; confidence?:string; disclaimer?:string;
}
export interface Analysis {
 job_id?:string; method?:string; model?:string|null; jd_analysis?:JdAnalysis; fit_analysis?:FitAnalysis;
 fit_score?:number|null; fit_label?:string; warnings?:string[]; created_at?:string; updated_at?:string; match_details?:MatchDetails|null;
}
export interface AnalysisStatusView {
 job_id:string; status:AnalysisStatus; label:string; error?:string|null; attempts:number; trigger?:string|null;
 requested_at?:string|null; started_at?:string|null; finished_at?:string|null; elapsed_seconds?:number|null;
 timeout_seconds?:number|null; queue_position?:number|null; worker_active:boolean; ai_configured:boolean; model?:string|null;
 has_result:boolean; waiting_for_worker?:boolean; method?:string|null; result_model?:string|null; result_updated_at?:string|null; poll_after_ms:number;
}
export interface FreshnessView {
 state:Freshness; reason:string; first_seen_at:string; last_seen_at?:string|null; last_verified_at?:string|null;
 posted_at?:string|null; missed_checks:number; source_closed_at?:string|null; reposted_at?:string|null; repost_count:number;
 repost_of?:string|null; lifecycle_override?:string|null; lifecycle_note?:string|null; apply_url?:string|null;
 source_metadata:Record<string,unknown>;
}
export interface SourceLink { id:string; source:string; source_job_id?:string|null; job_url?:string|null; apply_url?:string|null; posted_at?:string|null; match_reason:'origin'|'same_url'|'same_content'|string; first_seen_at:string; last_seen_at:string }
export interface ProfileMatch { profile_id:string; profile_name:string; matched_terms:Record<string,unknown>; first_matched_at:string; last_matched_at:string; first_run_id?:string|null; last_run_id?:string|null }
export interface RelatedJob { id:string; title:string; company:string; source:string; location?:string|null; status:string; first_seen_at:string; relation:'possible_duplicate'|'repost_of'|'reposted_as'|string }
export interface JobEvent { id:string; job_id:string; event_type:string; from_status?:string|null; to_status?:string|null; note?:string|null; created_at:string }
export interface Workspace {
 job:Job; freshness:FreshnessView; analysis_status:AnalysisStatusView; analysis?:Analysis|null;
 sources:SourceLink[]; profile_matches:ProfileMatch[]; related_jobs:RelatedJob[]; events:JobEvent[];
}
export interface SourceResult {
 source:string; name:string; status:'running'|'ok'|'failed'; error?:string|null; error_kind?:string|null;
 requests:number; fetched:number; valid:number; rejected:number; skipped:number; matched:number;
 inserted:number; updated:number; unchanged:number; duplicates:number; failed:number; warnings:string[]; duration_ms:number;
}
export interface SearchRun {
 id:string; status:'running'|'completed'|'partial'|'failed'; trigger:string; started_at:string; completed_at?:string|null;
 sources_attempted:string[]; sources_succeeded:string[]; sources_failed:Array<{source:string; name:string; error:string}>;
 discovered:number; matched:number; inserted:number; updated:number; unchanged:number; duplicates:number;
 skipped:number; rejected:number; failed:number; queued_for_analysis:number; analyzed:number; analysis_failed:number;
 awaiting_analysis:number; analysis_state:'idle'|'running'|'completed'|'skipped'|'stopped'|'handed_off';
 analysis_message?:string|null; ai_model?:string|null; source_results:SourceResult[]; error?:string|null; notice?:string;
 profile_id?:string|null; profile_name?:string|null;
}
export type SkillClassification='demonstrated'|'needs_strengthening'|'learning'|'interested'
export type EmploymentType='full_time'|'part_time'|'contract'|'internship'
export type ExperienceMode='any'|'profile'|'manual'
export interface ProfileSkill { name:string; category?:string|null; classification:SkillClassification; in_career_profile?:boolean }
/** Editable fields of a search profile (create / full replace). */
export interface SearchProfileInput {
 name:string; description?:string|null; enabled:boolean;
 job_titles:string[]; title_synonyms:string[]; include_keywords:string[]; exact_phrases:string[]; exclude_keywords:string[];
 skills:ProfileSkill[]; domain_tags:string[]; locations:string[]; work_modes:string[]; employment_types:EmploymentType[];
 experience_mode:ExperienceMode; min_experience_years?:number|null; max_experience_years?:number|null;
 salary_min?:number|null; salary_currency?:string|null; preferred_companies:string[]; excluded_companies:string[];
 enabled_sources:string[]; max_results_per_source:number; max_age_days:number; auto_analyze:boolean;
 schedule_enabled:boolean; schedule_interval_hours:number;
 /** india (default for new profiles) | global | all */
 discovery_scope?:DiscoveryScope;
}
export interface SearchProfile extends SearchProfileInput {
 id:string; next_run_at?:string|null; last_run_at?:string|null; last_run_id?:string|null;
 last_run_status?:SearchRun['status']|null; matched_jobs:number; created_at:string; updated_at:string;
}
export interface CareerDefaults {
 has_profile:boolean; total_years?:number|null; recent_titles:string[];
 skills:Array<{name:string; category?:string|null}>; location?:string|null;
}
export interface SearchPreferences {
 keywords:string[]; locations:string[]; work_modes:string[]; excluded_keywords:string[]; excluded_companies:string[];
 enabled_sources:string[]; max_results_per_source:number; max_age_days:number; auto_analyze:boolean; updated_at:string;
}
export interface AiStatus {
 provider:string; configured:boolean; base_url:string; model?:string|null; reachable:boolean; version?:string|null;
 model_available?:boolean|null; available_models:string[]; timeout_seconds?:number|null; num_ctx?:number|null; num_predict?:number|null; error?:string|null;
}
/** Shared JSON request helper (also used by api/sources.ts). */
export async function request<T>(path:string, options?:RequestInit):Promise<T>{
 let response:Response
 try{response=await authFetch(`${API}${path}`,{...options,headers:{...(options?.body?{'Content-Type':'application/json'}:{}),...options?.headers}})}
 catch{throw new Error('Could not reach the backend. Check that it is running, then try again.')}
 if(!response.ok){let message=`Request failed (${response.status})`;try{const d=await response.json();message=d.message||d.error||message}catch{/* keep HTTP message */};throw new Error(message)}
 if(response.status===204)return undefined as T
 return response.json() as Promise<T>
}
const qs=(params:Record<string,string|undefined>)=>Object.entries(params).filter(([,v])=>v).map(([k,v])=>`${k}=${encodeURIComponent(v as string)}`).join('&')
export const listJobs=(searchProfileId?:string,view?:InboxView)=>request<Job[]>(`/jobs?limit=300${searchProfileId||(view&&view!=='all')?'&'+qs({search_profile_id:searchProfileId,view:view&&view!=='all'?view:undefined}):''}`)
export const getJob=(id:string)=>request<Job>(`/jobs/${id}`)
export const createJob=(data:Partial<Job>)=>request<Job>('/jobs',{method:'POST',body:JSON.stringify(data)})
export const updateJob=(id:string,data:Partial<Job>)=>request<Job>(`/jobs/${id}`,{method:'PUT',body:JSON.stringify(data)})
/** Quick triage: status and/or notes only (`PATCH /jobs/{id}`). Empty notes clear the field. */
export const patchJob=(id:string,data:{status?:JobStatus; notes?:string; decision_notes?:string})=>request<Job>(`/jobs/${id}`,{method:'PATCH',body:JSON.stringify(data)})
export const deleteJob=(id:string)=>request<unknown>(`/jobs/${id}`,{method:'DELETE'})
/** Job fields extracted from a URL (backend `JobInput`; missing values are null or empty). */
export interface ExtractedJob {
 company?:string|null; title?:string|null; location?:string|null; work_arrangement?:string|null;
 employment_type?:string|null; salary_text?:string|null; job_url?:string|null; description?:string|null; notes?:string|null;
}
/** Response of `POST /jobs/extract` (backend `ExtractResult`). Nothing is saved. */
export interface ExtractResult { draft:ExtractedJob; method:string; warnings:string[] }
export const extractJob=(url:string)=>request<ExtractResult>('/jobs/extract',{method:'POST',body:JSON.stringify({url})})
/** Queues the analysis and returns immediately (202) with its status; poll getAnalysisStatus. */
export const analyzeJob=(id:string)=>request<AnalysisStatusView>(`/jobs/${id}/analyze`,{method:'POST',body:JSON.stringify({})})
export const getAnalysisStatus=(id:string)=>request<AnalysisStatusView>(`/jobs/${id}/analysis/status`)
export const retryFailedAnalyses=()=>request<{queued:number}>('/jobs/analysis/retry-failed',{method:'POST',body:JSON.stringify({})})
export const getJobAnalysis=(id:string)=>request<Analysis>(`/jobs/${id}/analysis`)
export const getJobEvents=(id:string)=>request<JobEvent[]>(`/jobs/${id}/events`)
export const getWorkspace=(id:string)=>request<Workspace>(`/jobs/${id}/workspace`)
export const updateLifecycle=(id:string,state:'active'|'expired'|'closed'|null,note?:string)=>request<FreshnessView>(`/jobs/${id}/lifecycle`,{method:'PUT',body:JSON.stringify({state,note:note||null})})
// Search engine
export const startSearch=(keywords:string[])=>request<SearchRun>('/jobs/search',{method:'POST',body:JSON.stringify({keywords,wait_seconds:0})})
export const getSearchRun=(id:string)=>request<SearchRun>(`/jobs/search/runs/${id}`)
export const getLatestSearchRun=()=>request<SearchRun>('/jobs/search/runs/latest')
export const getSearchPreferences=()=>request<SearchPreferences>('/jobs/search/preferences')
export const getAiStatus=()=>request<AiStatus>('/ai/status')
export const listSearchRuns=(profileId?:string,limit=10)=>request<SearchRun[]>(`/jobs/search/runs?limit=${limit}${profileId?`&profile_id=${encodeURIComponent(profileId)}`:''}`)
// Search profiles
export const listSearchProfiles=()=>request<SearchProfile[]>('/jobs/search/profiles')
export const getCareerDefaults=()=>request<CareerDefaults>('/jobs/search/profiles/career-defaults')
export const createSearchProfile=(data:SearchProfileInput)=>request<SearchProfile>('/jobs/search/profiles',{method:'POST',body:JSON.stringify(data)})
export const updateSearchProfile=(id:string,data:SearchProfileInput)=>request<SearchProfile>(`/jobs/search/profiles/${id}`,{method:'PUT',body:JSON.stringify(data)})
export const deleteSearchProfile=(id:string)=>request<void>(`/jobs/search/profiles/${id}`,{method:'DELETE'})
export const duplicateSearchProfile=(id:string)=>request<SearchProfile>(`/jobs/search/profiles/${id}/duplicate`,{method:'POST'})
export const runSearchProfile=(id:string)=>request<SearchRun>(`/jobs/search/profiles/${id}/run`,{method:'POST',body:JSON.stringify({wait_seconds:0})})
export const sourceName=(id?:string|null)=>({remotive:'Remotive',jobicy:'Jobicy',remoteok:'Remote OK',greenhouse:'Greenhouse',lever:'Lever',ashby:'Ashby',recruitee:'Recruitee',workable:'Workable',smartrecruiters:'SmartRecruiters',manual:'Manual',adzuna:'Adzuna',jooble:'Jooble',web:'Employer site',web_search:'Web search',ats_boards:'Company ATS boards',career_pages:'Career pages'} as Record<string,string>)[id??'manual']??(id??'Manual')
export const freshnessLabel=(f?:string|null)=>({new:'New',active:'Active',possibly_expired:'Possibly expired',expired:'Expired',reposted:'Reposted',closed:'Closed'} as Record<string,string>)[f??'active']??'Active'
