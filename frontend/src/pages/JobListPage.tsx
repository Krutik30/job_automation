import { useState, type ReactNode } from 'react'
import { patchJob, type Job } from '../api/jobs'
import JobCard from '../components/JobCard'
import JobDetail from '../components/JobDetail'

/** A list of job cards with the workspace opening as a sheet; used by the
 *  Home sections and Saved Jobs. */
export function JobCardList({
  jobs,
  setJobs,
  onOpenResumeStudio,
  empty,
}: {
  jobs: Job[]
  setJobs: (update: (jobs: Job[]) => Job[]) => void
  onOpenResumeStudio: (job: Job) => void
  empty: ReactNode
}) {
  const [selected, setSelected] = useState<Job | null>(null)
  const [error, setError] = useState('')
  const update = (job: Job) => {
    setJobs((list) => list.map((j) => (j.id === job.id ? { ...j, ...job } : j)))
    setSelected((s) => (s?.id === job.id ? { ...s, ...job } : s))
  }
  async function toggleSave(job: Job) {
    const next = job.status === 'shortlisted' ? 'reviewed' : 'shortlisted'
    try {
      update({ ...(await patchJob(job.id, { status: next })), status: next })
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not update the job')
    }
  }
  return (
    <>
      {error && <div className="alert alert-error" role="alert"><p>{error}</p></div>}
      {jobs.length === 0 ? (
        empty
      ) : (
        <div className="card-list">
          {jobs.map((job) => (
            <JobCard key={job.id} job={job} selected={selected?.id === job.id} onSelect={setSelected} onToggleSave={(j) => void toggleSave(j)} />
          ))}
        </div>
      )}
      {selected && (
        <JobDetail
          job={selected}
          onClose={() => setSelected(null)}
          onJobChanged={update}
          onDeleted={(id) => {
            setJobs((list) => list.filter((j) => j.id !== id))
            setSelected(null)
          }}
          onOpenResumeStudio={onOpenResumeStudio}
        />
      )}
    </>
  )
}
