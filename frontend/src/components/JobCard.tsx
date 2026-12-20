import { REGION_LABEL, sourceName, type Job } from '../api/jobs'
import { experienceText, matchTier, postedDaysAgo, readable, relative, salaryText } from '../lib/format'

interface Props {
  job: Job
  selected?: boolean
  onSelect: (job: Job) => void
  onToggleSave: (job: Job) => void
}

/** Compact, scannable job card. Badges are limited to: freshness (new /
 *  recent), match tier, saved. */
export default function JobCard({ job, selected, onSelect, onToggleSave }: Props) {
  const tier = matchTier(job)
  const days = postedDaysAgo(job)
  const isNew = job.first_seen_at ? Date.now() - new Date(job.first_seen_at).getTime() < 36 * 3_600_000 : false
  const saved = job.status === 'shortlisted'
  const skills = (job.required_skills ?? []).slice(0, 4)
  const missing = (job.missing_skills ?? []).length
  const exp = experienceText(job)
  const salary = salaryText(job)
  const meta = [job.location || 'Location not stated', job.work_arrangement && job.work_arrangement !== 'unknown' ? readable(job.work_arrangement) : null, exp, salary]
    .filter(Boolean)
    .join(' · ')

  return (
    <article className={`job-card ${selected ? 'is-selected' : ''} ${job.status === 'rejected' ? 'is-muted' : ''}`}>
      <button className="job-card-main" onClick={() => onSelect(job)} aria-current={selected ? 'true' : undefined}>
        <div className="job-card-top">
          <span className="job-card-logo" aria-hidden="true">{job.company.slice(0, 1).toUpperCase()}</span>
          <div className="job-card-title">
            <h3>{job.title}</h3>
            <p>{job.company}</p>
          </div>
          <span className={`fit-pill fit-${tier.key}`} title={job.match_explanation ?? tier.label}>
            {job.fit_score != null && tier.key !== 'unknown' ? `${job.fit_score}` : '—'}
            <small>{tier.label}</small>
          </span>
        </div>
        <p className="job-card-meta">{meta}</p>
        {skills.length > 0 && (
          <div className="job-card-skills">
            {skills.map((s) => (
              <span key={s} className={(job.matching_skills ?? []).includes(s) ? 'has' : ''}>{s}</span>
            ))}
            {missing > 0 && <em>{missing} missing</em>}
          </div>
        )}
        <div className="job-card-foot">
          {isNew && <span className="tag tag-new">New</span>}
          {days != null && days <= 3 && !isNew && <span className="tag tag-recent">Recent</span>}
          <span>{days != null ? (days === 0 ? 'Posted today' : `Posted ${days}d ago`) : `Found ${relative(job.first_seen_at ?? job.created_at)}`}</span>
          <span>via {sourceName(job.source)}{(job.source_count ?? 0) > 1 ? ` +${(job.source_count ?? 1) - 1}` : ''}</span>
          {job.region && (
            <span className={`tag region-tag region-${job.region}`} title={job.eligibility ?? REGION_LABEL[job.region]}>
              {REGION_LABEL[job.region]}{job.region === 'country' && job.country_code ? ` · ${job.country_code}` : ''}
            </span>
          )}
          {(job.possible_duplicates ?? 0) > 0 && <span className="tag" title="Possibly the same vacancy as another saved job — review it under Possible duplicates">Possible duplicate</span>}
          {job.extraction_confidence === 'low' && (
            <span className="tag" title="Found by web discovery on a page without structured job data. Check the title, company and location on the original posting.">Uncertain extraction</span>
          )}
        </div>
      </button>
      <button
        className={`save-btn ${saved ? 'is-saved' : ''}`}
        aria-label={saved ? 'Remove from interested jobs' : 'Mark interested (saves the job and prepares an application)'}
        title={saved ? 'Interested' : 'Mark interested — saves the job and prepares an application'}
        aria-pressed={saved}
        onClick={() => onToggleSave(job)}
      >
        {saved ? '★' : '☆'}
      </button>
    </article>
  )
}
