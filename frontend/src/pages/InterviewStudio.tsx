import { href } from '../lib/router'

/** Interview preparation is not implemented yet (roadmap). This page says so
 *  instead of showing placeholder content. */
export default function InterviewStudio() {
  return (
    <div className="page page-narrow">
      <header className="page-head">
        <div>
          <h1>Interview Studio</h1>
          <p className="muted">Interview rounds, question preparation and resume defense are planned for a later milestone.</p>
        </div>
      </header>
      <div className="empty">
        <h3>Not available yet</h3>
        <p>Until then, use each job's workspace for notes and the JD analysis to prepare, and Resume Studio for your tailored resume.</p>
        <div className="row">
          <a className="btn btn-secondary" href={href('applications')}>Open applications</a>
          <a className="btn btn-ghost" href={href('resume')}>Open Resume Studio</a>
        </div>
      </div>
    </div>
  )
}
