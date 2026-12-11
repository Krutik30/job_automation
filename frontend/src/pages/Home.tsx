import { useCallback, useEffect, useState } from 'react'
import { searchJobs } from '../api/discovery'
import type { Job } from '../api/jobs'
import DiscoveryStatusBar from '../components/DiscoveryStatusBar'
import { href } from '../lib/router'
import { JobCardList } from './JobListPage'

interface Counts {
  saved: number
  applied: number
  newToday: number
}

/** Personal overview built only from real data. */
export default function Home({ onOpenResumeStudio }: { onOpenResumeStudio: (job: Job) => void }) {
  const [fresh, setFresh] = useState<Job[]>([])
  const [best, setBest] = useState<Job[]>([])
  const [counts, setCounts] = useState<Counts | null>(null)
  const [error, setError] = useState('')

  const load = useCallback(async () => {
    try {
      const [newest, ranked, saved, applied] = await Promise.all([
        searchJobs({ sort: 'discovered', view: 'new', limit: 6 }),
        searchJobs({ sort: 'match', limit: 30 }),
        searchJobs({ status: 'shortlisted', sort: 'newest', limit: 500 }),
        searchJobs({ status: 'applied', sort: 'newest', limit: 500 }),
      ])
      setFresh(newest)
      setBest(ranked.filter((j) => (j.match_tier ?? 5) <= 2 && j.status !== 'rejected').slice(0, 6))
      setCounts({ saved: saved.length, applied: applied.length, newToday: newest.length })
      setError('')
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load your overview')
    }
  }, [])
  useEffect(() => {
    void load()
  }, [load])

  return (
    <div className="page">
      <header className="page-head">
        <div>
          <h1>Home</h1>
          <p className="muted">Your job search at a glance.</p>
        </div>
        <a className="btn btn-primary" href={href('discover')}>Discover jobs</a>
      </header>
      <DiscoveryStatusBar onFinished={load} />
      {error && <div className="alert alert-error" role="alert"><p>{error}</p></div>}

      <div className="stat-row">
        <a className="stat" href={href('discover')}><strong>{counts ? fresh.length : '—'}</strong><span>New in the last 3 days</span></a>
        <a className="stat" href={href('saved')}><strong>{counts?.saved ?? '—'}</strong><span>Saved jobs</span></a>
        <a className="stat" href={href('applications')}><strong>{counts?.applied ?? '—'}</strong><span>Applied</span></a>
        <a className="stat" href={href('insights')}><strong>→</strong><span>Career insights</span></a>
      </div>

      <section className="home-section">
        <div className="section-head"><h2>Strongest matches</h2><a href={href('discover')}>See all</a></div>
        <JobCardList jobs={best} setJobs={setBest} onOpenResumeStudio={onOpenResumeStudio}
          empty={<p className="muted">No strong or good matches yet. Matches appear after discovery scores jobs against your career profile.</p>} />
      </section>
      <section className="home-section">
        <div className="section-head"><h2>Newly discovered</h2><a href={href('discover')}>See all</a></div>
        <JobCardList jobs={fresh} setJobs={setFresh} onOpenResumeStudio={onOpenResumeStudio}
          empty={<p className="muted">Nothing new in the last 3 days.</p>} />
      </section>
      <p className="muted small">Follow-up reminders are not tracked yet; use notes in each job's workspace.</p>
    </div>
  )
}
