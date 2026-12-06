
const API='/api/v1'
export type JobStatus='new'|'awaiting_review'|'reviewed'|'shortlisted'|'rejected'|'applied'
export interface Job {
 id:string; company:string; title:string; location?:string|null; work_arrangement?:string;
 employment_type?:string|null; salary_text?:string|null; salary_min?:number|null; salary_max?:number|null;
 salary_currency?:string|null; source?:string; job_url?:string|null; description?:string;
 status:JobStatus; notes?:string|null; decision_notes?:string|null; posted_at?:string|null;
 created_at?:string; updated_at?:string; fit_score?:number|null; fit_label?:string|null;
}
export interface Analysis {
 method?:string; model?:string|null; jd_analysis?:Record<string,unknown>; fit_analysis?:Record<string,unknown>;
 fit_score?:number|null; fit_label?:string; warnings?:string[]; updated_at?:string;
}
async function request<T>(path:string, options?:RequestInit):Promise<T>{
 const response=await fetch(`${API}${path}`,{...options,headers:{...(options?.body?{'Content-Type':'application/json'}:{}),...options?.headers}})
 if(!response.ok){let message=`Request failed (${response.status})`;try{const d=await response.json();message=d.message||d.error||message}catch{};throw new Error(message)}
 if(response.status===204)return undefined as T
 return response.json() as Promise<T>
}
export const listJobs=()=>request<Job[]>('/jobs')
export const createJob=(data:Partial<Job>)=>request<Job>('/jobs',{method:'POST',body:JSON.stringify(data)})
export const updateJob=(id:string,data:Partial<Job>)=>request<Job>(`/jobs/${id}`,{method:'PUT',body:JSON.stringify(data)})
export const deleteJob=(id:string)=>request<unknown>(`/jobs/${id}`,{method:'DELETE'})
export const extractJob=(url:string)=>request<Record<string,unknown>>('/jobs/extract',{method:'POST',body:JSON.stringify({url})})
export const analyzeJob=(id:string)=>request<Analysis>(`/jobs/${id}/analyze`,{method:'POST',body:JSON.stringify({})})
export const getJobAnalysis=(id:string)=>request<Analysis>(`/jobs/${id}/analysis`)
export const getJobEvents=(id:string)=>request<Array<Record<string,unknown>>>(`/jobs/${id}/events`)
