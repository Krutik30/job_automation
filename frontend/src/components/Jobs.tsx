
import { safeUrl } from '../lib/format'
import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react'
import { analyzeJob, createJob, deleteJob, extractJob, getAnalysisStatus, getJob, getJobAnalysis, listJobs, patchJob, sourceName, freshnessLabel, type Analysis, type AnalysisStatusView, type InboxView, type Job, type JobStatus, type MatchDetails, type SearchProfile } from '../api/jobs'
import JobSearchPanel from './JobSearchPanel'
import SearchProfiles from './SearchProfiles'
import JobWorkspace from './JobWorkspace'
import './Jobs.css'

const statuses:JobStatus[]=['new','awaiting_review','reviewed','shortlisted','rejected','applied']
const empty={company:'',title:'',location:'',work_arrangement:'unknown',employment_type:'',salary_text:'',job_url:'',description:'',notes:''}
const readable=(s:string)=>s.replaceAll('_',' ').replace(/\b\w/g,c=>c.toUpperCase())
function asText(v:unknown):string { if(typeof v==='string')return v; if(v==null)return ''; return JSON.stringify(v,null,2) }
const strings=(v:unknown):string[]=>Array.isArray(v)?v.filter((x):x is string=>typeof x==='string'):[]
/** Employer / source application URL, falling back to the posting URL. */
const applyUrl=(job:Job)=>safeUrl(job.apply_url)||safeUrl(job.job_url)
/** Use an extracted value only when it is a non-empty string; otherwise keep what the form had. */
const pick=(value:string|null|undefined,previous:string)=>typeof value==='string'&&value.trim()?value:previous
const sleep=(ms:number)=>new Promise<void>(resolve=>setTimeout(resolve,ms))
/** How `POST /jobs/extract` read the page (`method` values from backend/src/jobs/extract.rs). */
const EXTRACT_METHODS:Record<string,string>={greenhouse_api:'the Greenhouse API',lever_api:'the Lever API',ashby_api:'the Ashby API',json_ld:'the page’s structured job data',page_text:'the page text (check the details carefully)'}
/** Queued or being analyzed: keep polling. */
const inProgress=(status:string|null|undefined)=>status==='pending'||status==='running'
/** Button text while an analysis is queued or running. */
function progressLabel(s:AnalysisStatusView|null){
 if(!s)return 'Queuing…'
 if(s.status==='pending')return s.queue_position?`Queued (${s.queue_position} ahead)…`:'Queued…'
 return s.elapsed_seconds!=null?`Analyzing… ${s.elapsed_seconds}s`:'Analyzing…'
}

function AiBadge({job}:{job:Job}){
 if(job.fit_score!=null)return <strong className="fit-score" title={job.match_explanation??undefined}>{job.fit_score}% match{job.analysis_method==='rules'?' (rules)':''}{job.analysis_status==='pending'||job.analysis_status==='running'?' · updating':''}</strong>
 switch(job.analysis_status){
  case 'pending':return <span className="ai-state ai-pending" title={job.analysis_error??'Waiting for Ollama'}>AI pending</span>
  case 'running':return <span className="ai-state ai-running">AI analyzing…</span>
  case 'failed':return <span className="ai-state ai-failed" title={job.analysis_error??undefined}>AI failed</span>
  default:return null
 }
}

function Skills({job}:{job:Job}){
 const matched=strings(job.matching_skills),missing=strings(job.missing_skills)
 if(!matched.length&&!missing.length)return null
 return <div className="job-skills">{matched.slice(0,5).map(s=><span key={`m-${s}`} className="skill-match">✓ {s}</span>)}{missing.slice(0,4).map(s=><span key={`x-${s}`} className="skill-missing">✗ {s}</span>)}</div>
}

function MatchView({d,label,updated}:{d:MatchDetails;label?:string;updated?:string}){
 const bars:Array<[string,number]>=[['Skills',d.skill_score],['Experience',d.experience_score],['Role fit',d.role_score],['Location',d.location_score]]
 return <div className="match-view">
  <div className="analysis-score"><b>{d.overall_score}</b><span>/ 100 · {readable(label??'')} · {d.provider} {d.model}{updated?` · ${new Date(updated).toLocaleString()}`:''}</span></div>
  <div className="score-bars">{bars.map(([name,value])=><div key={name}><span>{name}</span><i><em style={{width:`${value}%`}}/></i><b>{value}</b></div>)}</div>
  {d.explanation&&<p>{d.explanation}</p>}
  {d.matching_evidence.length>0&&<><h4>Matching skills (backed by your saved records)</h4><ul className="evidence-list">{d.matching_evidence.map(m=><li key={m.skill}><b>{m.skill}</b> <small>{m.importance}</small>{m.note?` — ${m.note}`:''}<div className="evidence-refs">{m.evidence.map((e,i)=><span key={i}>{e.label}</span>)}</div></li>)}</ul></>}
  {(d.missing_required_skills.length>0||d.missing_preferred_skills.length>0)&&<><h4>Missing skills</h4><div className="job-skills">{d.missing_required_skills.map(s=><span key={`r-${s}`} className="skill-missing">✗ {s} · required</span>)}{d.missing_preferred_skills.map(s=><span key={`p-${s}`} className="skill-missing soft">✗ {s} · preferred</span>)}</div></>}
  {d.concerns.length>0&&<><h4>Concerns</h4><ul className="evidence-list">{d.concerns.map((c,i)=><li key={i}>{c}</li>)}</ul></>}
  {d.location_note&&<p><b>Location ({d.location_fit}):</b> {d.location_note}</p>}
  <h4>Score breakdown</h4><ul className="evidence-list">{d.score_breakdown.map((s,i)=><li key={i}>{s}</li>)}</ul>
 </div>
}

interface JobsProps {
 /** Open the selected job in Resume Studio (optional; hidden when not provided). */
 onOpenResumeStudio?:(job:Job)=>void
 /** Changes when another section (e.g. a board import) added jobs. */
 refreshToken?:number
}

export default function Jobs({onOpenResumeStudio,refreshToken}:JobsProps={}){
 const [jobs,setJobs]=useState<Job[]>([]),[loading,setLoading]=useState(true),[error,setError]=useState(''),[query,setQuery]=useState(''),[status,setStatus]=useState('all'),[form,setForm]=useState(empty),[showForm,setShowForm]=useState(false),[saving,setSaving]=useState(false),[url,setUrl]=useState(''),[extracting,setExtracting]=useState(false),[selected,setSelected]=useState<Job|null>(null),[analysis,setAnalysis]=useState<Analysis|null>(null),[analyzing,setAnalyzing]=useState(false),[sort,setSort]=useState<'newest'|'match'>('newest')
 // Search profiles (for the "found by profile" filter).
 const [profiles,setProfiles]=useState<SearchProfile[]>([]),[profileFilter,setProfileFilter]=useState('')
 // URL extraction notes (method and backend warnings) shown under the import box.
 const [extractNote,setExtractNote]=useState<string[]>([])
 // Server-side inbox view (freshness / fit / triage) and a counter that tells
 // the open workspace to reload after analysis or status changes.
 const [view,setView]=useState<InboxView>('all'),[wsVersion,setWsVersion]=useState(0)
 // Analysis progress for the open job. `selectedIdRef` lets an in-flight poll
 // notice that the drawer was closed or switched; `watchRef` identifies the
 // current poll so an older one stops when a new one starts.
 const [analysisStatus,setAnalysisStatus]=useState<AnalysisStatusView|null>(null)
 const selectedIdRef=useRef<string|null>(null),watchRef=useRef<symbol|null>(null)
 useEffect(()=>{selectedIdRef.current=selected?.id??null},[selected?.id])
 useEffect(()=>()=>{watchRef.current=null},[])
 const refresh=useCallback(async()=>{setError('');try{const result=await listJobs(profileFilter||undefined,view);setJobs(Array.isArray(result)?result:((result as unknown as {jobs?:Job[]}).jobs??[]))}catch(e){setError(e instanceof Error?e.message:'Could not load jobs')}finally{setLoading(false)}},[profileFilter,view])
 const profilesChanged=useCallback((list:SearchProfile[])=>{setProfiles(list);setProfileFilter(f=>f&&!list.some(p=>p.id===f)?'':f)},[])
 const showProfileJobs=(id:string)=>{setProfileFilter(id);document.getElementById('jobs-toolbar')?.scrollIntoView({behavior:'smooth'})}
 useEffect(()=>{void refresh()},[refresh,refreshToken])
 const filtered=useMemo(()=>{const list=jobs.filter(j=>(status==='all'||j.status===status)&&`${j.title} ${j.company} ${j.location??''} ${j.description??''} ${j.description_preview??''} ${sourceName(j.source)}`.toLowerCase().includes(query.toLowerCase()));return sort==='match'?[...list].sort((a,b)=>(b.fit_score??-1)-(a.fit_score??-1)):list},[jobs,status,query,sort])
 async function submit(e:FormEvent){e.preventDefault();setSaving(true);setError('');try{const created=await createJob({...form,company:form.company.trim(),title:form.title.trim(),source:'manual'});setJobs(p=>[created,...p]);setForm(empty);setShowForm(false);setExtractNote([]);stopWatching();setAnalysis(null);setSelected(created)}catch(err){setError(err instanceof Error?err.message:'Save failed')}finally{setSaving(false)}}
 /** Fill the add-job form from `POST /jobs/extract` (`{draft, method, warnings}`). Nothing is saved until the user submits. */
 async function extract(){
  const target=url.trim();if(!target)return
  setExtracting(true);setError('');setExtractNote([])
  try{
   const {draft,method,warnings}=await extractJob(target)
   setForm(p=>({...p,
    company:pick(draft.company,p.company),title:pick(draft.title,p.title),location:pick(draft.location,p.location),
    work_arrangement:pick(draft.work_arrangement,p.work_arrangement),employment_type:pick(draft.employment_type,p.employment_type),
    salary_text:pick(draft.salary_text,p.salary_text),job_url:pick(draft.job_url,target),
    description:pick(draft.description,p.description),notes:pick(draft.notes,p.notes),
   }))
   setExtractNote([`Extracted from ${EXTRACT_METHODS[method]??readable(method)}. Review the details before saving.`,...(warnings??[])])
   setShowForm(true)
  }catch(e){setError(e instanceof Error?e.message:'Could not extract job')}
  finally{setExtracting(false)}
 }
 async function changeStatus(job:Job,next:JobStatus){try{const updated=await patchJob(job.id,{status:next});setJobs(p=>p.map(x=>x.id===job.id?{...x,...updated,status:next}:x));setSelected(p=>p?.id===job.id?{...p,...updated,status:next}:p);setWsVersion(v=>v+1)}catch(e){setError(e instanceof Error?e.message:'Status update failed')}}
 /** Stop any analysis poll and clear its progress (drawer switched, closed or replaced). */
 function stopWatching(){watchRef.current=null;setAnalysisStatus(null);setAnalyzing(false)}
 /** Copy an analysis status onto the job in the list and in the drawer. */
 function applyStatus(id:string,s:AnalysisStatusView){
  const patch={analysis_status:s.status,analysis_error:s.error??null}
  setJobs(p=>p.map(x=>x.id===id?{...x,...patch}:x))
  setSelected(p=>p?.id===id?{...p,...patch}:p)
 }
 /**
  * Follow a queued/running analysis until it completes or fails, then load
  * the stored result. `POST /jobs/{id}/analyze` only queues the work (202), so
  * the result has to be fetched separately once the worker is done.
  */
 async function watchAnalysis(id:string,first?:AnalysisStatusView){
  const token=Symbol('analysis-watch');watchRef.current=token
  const active=()=>watchRef.current===token&&selectedIdRef.current===id
  setAnalyzing(true)
  try{
   let status=first??await getAnalysisStatus(id)
   let failures=0
   while(inProgress(status.status)){
    if(!active())return
    setAnalysisStatus(status);applyStatus(id,status)
    await sleep(Math.max(1000,status.poll_after_ms||2000))
    if(!active())return
    // Tolerate brief network hiccups instead of freezing on "Analyzing…".
    try{status=await getAnalysisStatus(id);failures=0}catch(e){if(++failures>=5)throw e}
   }
   if(!active())return
   setAnalysisStatus(status);applyStatus(id,status)
   // A failed AI run can still leave a stored (rules-based) result to show.
   if(status.has_result){const result=await getJobAnalysis(id);if(active())setAnalysis(result)}
   if(status.status==='failed'&&active())setError(status.error?`Analysis failed: ${status.error}`:'Analysis failed')
   setWsVersion(v=>v+1)
   void refresh()
  }catch(e){if(active())setError(e instanceof Error?e.message:'Could not check the analysis status')}
  finally{if(watchRef.current===token){watchRef.current=null;setAnalyzing(false)}}
 }
 async function openJob(job:Job){
  stopWatching();setSelected(job);setAnalysis(null)
  getJob(job.id).then(full=>setSelected(p=>p?.id===job.id?{...p,...full}:p)).catch(()=>{/* keep list data */})
  try{const a=await getJobAnalysis(job.id);if(selectedIdRef.current===job.id)setAnalysis(a)}catch{/* analysis not yet run */}
  // Pick up an analysis that is already queued or running (e.g. after a search).
  if(inProgress(job.analysis_status)&&selectedIdRef.current===job.id)void watchAnalysis(job.id)
 }
 async function runAnalysis(){
  if(!selected)return
  const id=selected.id
  setError('');setAnalyzing(true);setAnalysisStatus(null)
  try{const queued=await analyzeJob(id);applyStatus(id,queued);await watchAnalysis(id,queued)}
  catch(e){setError(e instanceof Error?e.message:'Analysis failed');setAnalyzing(false)}
 }
 async function remove(job:Job){if(!confirm(`Delete ${job.title} at ${job.company}?`))return;try{await deleteJob(job.id);setJobs(p=>p.filter(x=>x.id!==job.id));setSelected(null)}catch(e){setError(e instanceof Error?e.message:'Delete failed')}}
 return <div className="jobs-area" id="jobs">
  <div className="jobs-heading"><div><p className="eyebrow">PART 1 · COLLECT & INTELLIGENCE</p><h1>Job Inbox</h1><p className="subtitle">Collect opportunities, understand the role, and decide what deserves your attention.</p></div><button className="jobs-primary" onClick={()=>setShowForm(v=>!v)}>＋ Add a job</button></div>
  <div className="jobs-stats"><div><strong>{jobs.length}</strong><span>Total saved</span></div><div><strong>{jobs.filter(j=>j.status==='new'||j.status==='awaiting_review').length}</strong><span>To review</span></div><div><strong>{jobs.filter(j=>j.status==='shortlisted').length}</strong><span>Shortlisted</span></div><div><strong>{jobs.filter(j=>j.status==='applied').length}</strong><span>Applied</span></div></div>
  <SearchProfiles onJobsChanged={refresh} onProfilesChanged={profilesChanged} onShowJobs={showProfileJobs}/>
  <JobSearchPanel onJobsChanged={refresh}/>
  {error&&<div className="alert alert-error" role="alert"><strong>Request failed</strong><p>{error}</p></div>}
  <div className="jobs-import"><div><strong>Import from a job URL</strong><span>Paste a public job posting to extract its details.</span></div><div className="jobs-url"><input value={url} onChange={e=>setUrl(e.target.value)} type="url" placeholder="https://company.com/careers/job..." /><button onClick={()=>void extract()} disabled={extracting||!url.trim()}>{extracting?'Reading…':'Extract'}</button></div></div>
  {extractNote.length>0&&<ul className="jobs-extract-note" aria-live="polite">{extractNote.map((note,i)=><li key={i}>{note}</li>)}</ul>}
  {showForm&&<form className="jobs-form" onSubmit={submit}><div className="jobs-form-head"><h2>{form.job_url?'Review extracted job':'Add job manually'}</h2><button type="button" className="jobs-quiet" onClick={()=>setShowForm(false)}>Close</button></div><div className="jobs-fields">
   <label>Company *<input required value={form.company} onChange={e=>setForm({...form,company:e.target.value})}/></label><label>Role title *<input required value={form.title} onChange={e=>setForm({...form,title:e.target.value})}/></label><label>Location<input value={form.location} onChange={e=>setForm({...form,location:e.target.value})}/></label><label>Work mode<select value={form.work_arrangement} onChange={e=>setForm({...form,work_arrangement:e.target.value})}><option value="unknown">Unknown</option><option value="remote">Remote</option><option value="hybrid">Hybrid</option><option value="onsite">On-site</option></select></label><label>Employment type<input value={form.employment_type} onChange={e=>setForm({...form,employment_type:e.target.value})} placeholder="Full-time"/></label><label>Salary<input value={form.salary_text} onChange={e=>setForm({...form,salary_text:e.target.value})} placeholder="e.g. ₹18–24 LPA"/></label><label className="jobs-wide">Job URL<input type="url" value={form.job_url} onChange={e=>setForm({...form,job_url:e.target.value})}/></label><label className="jobs-wide">Job description<textarea rows={7} value={form.description} onChange={e=>setForm({...form,description:e.target.value})} placeholder="Paste the complete job description…"/></label><label className="jobs-wide">Your notes<textarea rows={2} value={form.notes} onChange={e=>setForm({...form,notes:e.target.value})}/></label></div><div className="jobs-form-actions"><button className="jobs-primary" disabled={saving}>{saving?'Saving…':'Save job'}</button></div></form>}
  <div className="jobs-toolbar" id="jobs-toolbar"><input aria-label="Search jobs" value={query} onChange={e=>setQuery(e.target.value)} placeholder="Search company, role, location, skills…"/><select aria-label="Filter status" value={status} onChange={e=>setStatus(e.target.value)}><option value="all">All statuses</option>{statuses.map(s=><option key={s} value={s}>{readable(s)}</option>)}</select>{profiles.length>0&&<select aria-label="Filter by search profile" value={profileFilter} onChange={e=>setProfileFilter(e.target.value)}><option value="">All search profiles</option>{profiles.map(p=><option key={p.id} value={p.id}>Found by: {p.name}</option>)}</select>}<select aria-label="Inbox view" value={view} onChange={e=>setView(e.target.value as InboxView)}><option value="all">All jobs</option><option value="new">New</option><option value="recent">Recent</option><option value="high_fit">High fit</option><option value="needs_analysis">Needs analysis</option><option value="analysis_failed">Analysis failed</option><option value="reposted">Reposted</option><option value="possibly_expired">Possibly expired</option><option value="expired">Expired</option><option value="shortlisted">Shortlisted</option><option value="rejected">Rejected</option></select><select aria-label="Sort jobs" value={sort} onChange={e=>setSort(e.target.value as 'newest'|'match')}><option value="newest">Newest first</option><option value="match">Best match first</option></select><button className="jobs-secondary" onClick={()=>void refresh()}>Refresh</button></div>
  {loading?<div className="jobs-empty"><div className="loader"/><h3>Loading your jobs…</h3></div>:filtered.length===0?<div className="jobs-empty"><div className="jobs-empty-icon">⌕</div><h3>{jobs.length?'No matching jobs':'Your inbox is ready'}</h3><p>{jobs.length?'Try another search or status filter.':'Click Search Now to collect jobs from free public feeds, or add a job manually / paste a job URL above.'}</p><button className="jobs-primary" onClick={()=>setShowForm(true)}>Add your first job</button></div>:<div className="jobs-list">{filtered.map(job=><article className="job-row" key={job.id} onClick={()=>void openJob(job)} tabIndex={0} onKeyDown={e=>e.key==='Enter'&&void openJob(job)}><div className="job-avatar">{job.company.slice(0,1).toUpperCase()}</div><div className="job-main"><h3>{job.title}</h3><p>{job.company}{job.location?` · ${job.location}`:''}</p><div className="job-meta"><span>{readable(job.work_arrangement??'unknown')}</span>{job.employment_type&&<span>{job.employment_type}</span>}{job.salary_text&&<span>{job.salary_text}</span>}{job.freshness&&job.freshness!=='active'&&<span className={`job-fresh fresh-${job.freshness}`} title={job.freshness_reason}>{freshnessLabel(job.freshness)}</span>}<span className="job-source">via {sourceName(job.source)}{(job.source_count??0)>1?` +${(job.source_count??1)-1}`:''}</span>{job.posted_at&&<span>Posted {job.posted_at}</span>}</div><Skills job={job}/></div><div className="job-right"><AiBadge job={job}/><span className={`job-status status-${job.status}`}>{readable(job.status)}</span><div className="job-actions">{applyUrl(job)&&<a className="jobs-apply" href={applyUrl(job)??undefined} target="_blank" rel="noreferrer" onClick={e=>e.stopPropagation()}>Apply ↗</a>}<button className="jobs-quiet" onClick={e=>{e.stopPropagation();void changeStatus(job,job.status==='shortlisted'?'reviewed':'shortlisted')}}>{job.status==='shortlisted'?'Unshortlist':'Shortlist'}</button></div></div></article>)}</div>}
  {selected&&<JobWorkspace key={selected.id} job={selected} analysis={analysis} version={wsVersion}
   legacyMatch={analysis?.match_details?<MatchView d={analysis.match_details} label={analysis.fit_label} updated={analysis.updated_at}/>:analysis&&!analysis.fit_analysis?.components?.length?<><h4>Fit reasoning</h4><pre>{asText(analysis.fit_analysis)}</pre></>:null}
   analyzing={analyzing} analyzeLabel={progressLabel(analysisStatus)} onAnalyze={()=>void runAnalysis()}
   onChangeStatus={next=>void changeStatus(selected,next)}
   onJobUpdated={updated=>{setSelected(p=>p?.id===updated.id?{...p,...updated}:p);setJobs(p=>p.map(x=>x.id===updated.id?{...x,...updated}:x))}}
   onOpenResumeStudio={onOpenResumeStudio?()=>{const job=selected;setSelected(null);onOpenResumeStudio(job)}:undefined}
   onDelete={()=>void remove(selected)} onClose={()=>setSelected(null)}/>}
 </div>
}
