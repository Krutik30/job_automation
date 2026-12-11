import { useEffect, useState } from 'react'
import { searchJobs } from '../api/discovery'
import type { Job } from '../api/jobs'
import { href } from '../lib/router'
import { JobCardList } from './JobListPage'

/** Shortlisted jobs (status `shortlisted`), best match first. */
export default function SavedJobs({ onOpenResumeStudio }: { onOpenResumeStudio: (job: Job) => void }) {
  const [jobs, setJobs] = useState<Job[]>([])
  const [loading, setLoading] = useState(true)
  const [error, setError] = useState('')
  useEffect(() => {
    let alive = true
    searchJobs({ status: 'shortlisted', sort: 'match', limit: 500 })
      .then((list) => alive && setJobs(list))
      .catch((e) => alive && setError(e instanceof Error ? e.message : 'Could not load saved jobs'))
      .finally(() => alive && setLoading(false))
    return () => {
      alive = false
    }
  }, [])
  // Unsaving removes the card from this page.
  const visible = jobs.filter((j) => j.status === 'shortlisted')
  return (
    <div className="page page-narrow">
      <header className="page-head">
        <div>
          <h1>Interested jobs</h1>
          <p className="muted">{loading ? 'Loading…' : `${visible.length} saved opportunities — each one gets an application prepared automatically`}</p>
        </div>
      </header>
      {error && <div className="alert alert-error" role="alert"><p>{error}</p></div>}
      {!loading && (
        <JobCardList
          jobs={visible}
          setJobs={(u) => setJobs(u)}
          onOpenResumeStudio={onOpenResumeStudio}
          empty={
            <div className="empty">
              <h3>No saved jobs yet</h3>
              <p>Use ☆ (Interested) on any job in Discover to keep it here and start preparing an application.</p>
              <a className="btn btn-primary" href={href('discover')}>Go to Discover</a>
            </div>
          }
        />
      )}
    </div>
  )
}
