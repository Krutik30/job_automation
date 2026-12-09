import {
  useCallback,
  useEffect,
  useState,
  type ChangeEvent,
  type FormEvent,
} from 'react'
import {
  getProfile,
  createProfile,
  updateProfile,
} from './api/client'
import type {
  UserProfile,
  ProfileInput,
  ProfileRequest,
} from './types/profile'
import './App.css'
import CareerData from './components/CareerData'
import Jobs from './components/Jobs'
import ResumeStudio from './components/ResumeStudio'
import SourceManagement from './components/SourceManagement'
import { useOnline } from './pwa'

/** Navigation shared by the desktop sidebar, the mobile menu and the
 *  mobile bottom bar. Planned entries are placeholders for later milestones. */
const NAV: Array<{ href: string; label: string; short?: string; group: string; planned?: string }> = [
  { href: '#dashboard', label: 'Dashboard', group: 'WORKSPACE', planned: 'Milestone 6' },
  { href: '#profile', label: 'My Profile', short: 'Profile', group: 'WORKSPACE' },
  { href: '#jobs', label: 'Job Inbox', short: 'Inbox', group: 'WORKSPACE' },
  { href: '#search-profiles', label: 'Search Profiles', group: 'WORKSPACE' },
  { href: '#sources', label: 'Sources', short: 'Sources', group: 'WORKSPACE' },
  { href: '#applications', label: 'Applications', group: 'WORKSPACE', planned: 'Milestones 3–4' },
  { href: '#resume', label: 'Resume Studio', short: 'Resume', group: 'CAREER TOOLS' },
  { href: '#interviews', label: 'Interview Preparation', group: 'CAREER TOOLS', planned: 'Milestone 5' },
]
/** Bottom bar on phones: the four most-used sections. */
const BOTTOM_NAV = ['#jobs', '#sources', '#resume', '#profile']

function NavLinks({ active, onNavigate }: { active: string; onNavigate?: () => void }) {
  let group = ''
  return (
    <nav aria-label="Main">
      {NAV.map((item) => {
        const heading = item.group !== group ? <p className="nav-heading">{(group = item.group)}</p> : null
        return (
          <div key={item.href}>
            {heading}
            {item.planned ? (
              <span className="nav-item nav-planned" aria-disabled="true" title={`Planned (${item.planned})`}>
                {item.label} <small>planned</small>
              </span>
            ) : (
              <a className={`nav-item ${active === item.href ? 'active' : ''}`} href={item.href} aria-current={active === item.href ? 'page' : undefined} onClick={onNavigate}>
                {item.label}
              </a>
            )}
          </div>
        )
      })}
    </nav>
  )
}

const emptyForm: ProfileInput = {
  full_name: '',
  email: '',
  headline: '',
  professional_summary: '',
  phone: '',
  location: '',
  linkedin_url: '',
  github_url: '',
  portfolio_url: '',
}

function App() {
  const [profile, setProfile] = useState<UserProfile | null>(null)
  const [form, setForm] = useState<ProfileInput>(emptyForm)
  const [loading, setLoading] = useState(true)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [success, setSuccess] = useState(false)
  // Job Inbox → Resume Studio hand-off (token re-triggers for the same job).
  const [resumeJobId, setResumeJobId] = useState<string | null>(null)
  const [resumeToken, setResumeToken] = useState(0)
  // Source imports add jobs: bump to refresh the Job Inbox.
  const [jobsToken, setJobsToken] = useState(0)
  const [activeHash, setActiveHash] = useState(() => window.location.hash || '#profile')
  const [menuOpen, setMenuOpen] = useState(false)
  const online = useOnline()

  useEffect(() => {
    const onHash = () => setActiveHash(window.location.hash || '#profile')
    window.addEventListener('hashchange', onHash)
    return () => window.removeEventListener('hashchange', onHash)
  }, [])

  const loadProfile = useCallback(async () => {
    setLoading(true)
    setError(null)

    try {
      const data = await getProfile()

      setProfile(data)

      if (data) {
        setForm({
          full_name: data.full_name ?? '',
          email: data.email ?? '',
          headline: data.headline ?? '',
          professional_summary: data.professional_summary ?? '',
          phone: data.phone ?? '',
          location: data.location ?? '',
          linkedin_url: data.linkedin_url ?? '',
          github_url: data.github_url ?? '',
          portfolio_url: data.portfolio_url ?? '',
        })
      } else {
        setForm({ ...emptyForm })
      }
    } catch (err: unknown) {
      setError(
        err instanceof Error
          ? err.message
          : 'Unable to load your profile.',
      )
    } finally {
      setLoading(false)
    }
  }, [])

  useEffect(() => {
    void loadProfile()
  }, [loadProfile])

  function handleChange(
    event: ChangeEvent<HTMLInputElement | HTMLTextAreaElement>,
  ){
    const { name, value } = event.target

    setForm((previous) => ({
      ...previous,
      [name]: value,
    }))

    setSuccess(false)
    setError(null)
  }

  async function handleSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault()

    setSaving(true)
    setError(null)
    setSuccess(false)

    const payload: ProfileRequest = {
      full_name: form.full_name.trim(),
      email: form.email.trim(),
      headline: form.headline.trim() || null,
      professional_summary: form.professional_summary.trim() || null,
      phone: form.phone.trim() || null,
      location: form.location.trim() || null,
      linkedin_url: form.linkedin_url.trim() || null,
      github_url: form.github_url.trim() || null,
      portfolio_url: form.portfolio_url.trim() || null,
    }

    try {
      const savedProfile = profile
        ? await updateProfile(payload)
        : await createProfile(payload)

      setProfile(savedProfile)

      setForm({
        full_name: savedProfile.full_name ?? '',
        email: savedProfile.email ?? '',
        headline: savedProfile.headline ?? '',
        professional_summary:
          savedProfile.professional_summary ?? '',
        phone: savedProfile.phone ?? '',
        location: savedProfile.location ?? '',
        linkedin_url: savedProfile.linkedin_url ?? '',
        github_url: savedProfile.github_url ?? '',
        portfolio_url: savedProfile.portfolio_url ?? '',
      })

      setSuccess(true)
    } catch (err: unknown) {
      setError(
        err instanceof Error
          ? err.message
          : 'Unable to save your profile.',
      )
    } finally {
      setSaving(false)
    }
  }

  return (
    <div className="app">
      <aside className="sidebar">
        <div className="brand">
          <div className="brand-icon">J</div>
          <span>Job Search OS</span>
        </div>
        <NavLinks active={activeHash} />
        <div className="sidebar-footer">Milestone 2 · Job Intelligence</div>
      </aside>

      {/* Phones: slide-in menu with the full navigation. */}
      {menuOpen && (
        <div className="mobile-menu-overlay" onClick={() => setMenuOpen(false)}>
          <div className="mobile-menu" role="dialog" aria-modal="true" aria-label="Menu" onClick={(e) => e.stopPropagation()}>
            <button className="mobile-menu-close" aria-label="Close menu" onClick={() => setMenuOpen(false)}>×</button>
            <NavLinks active={activeHash} onNavigate={() => setMenuOpen(false)} />
          </div>
        </div>
      )}

      <main className="main-content">
        <header className="topbar">
          <button className="menu-button" aria-label="Open menu" aria-expanded={menuOpen} onClick={() => setMenuOpen(true)}>☰</button>
          <span>Personal Job Search OS</span>
          <span className="environment">{online ? 'LOCAL · PRIVATE' : 'OFFLINE'}</span>
        </header>
        {!online && (
          <div className="offline-banner" role="status">
            You are offline. Saved pages stay visible, but searching, saving, analysis and exports need the backend — they will fail until you reconnect.
          </div>
        )}

        <section className="dashboard profile-dashboard" id="profile">
          <div className="page-heading">
            <div>
              <p className="eyebrow">YOUR CAREER WORKSPACE</p>
              <h1>My Profile</h1>
              <p className="subtitle">
                Manage your personal information and professional
                identity in one place.
              </p>
            </div>

            <div className="profile-indicator">
              <span className="indicator-dot" />
              {profile ? 'Profile created' : 'New profile'}
            </div>
          </div>

          {loading ? (
            <div className="state-card">
              <div className="loader" />
              <h2>Loading your profile</h2>
              <p>Connecting to your profile service...</p>
            </div>
          ) : (
            <>
              {error && (
                <div className="alert alert-error" role="alert">
                  <strong>Something went wrong</strong>
                  <p>{error}</p>
                  <button
                    type="button"
                    className="text-button"
                    onClick={() => void loadProfile()}
                  >
                    Try again
                  </button>
                </div>
              )}

              {success && (
                <div
                  className="alert alert-success"
                  role="status"
                >
                  <strong>Profile saved successfully!</strong>
                  <p>Your changes have been saved.</p>
                </div>
              )}

              <form onSubmit={handleSubmit}>
                <div className="form-card">
                  <div className="section-heading">
                    <div className="section-icon">01</div>
                    <div>
                      <h2>Personal information</h2>
                      <p>
                        Basic details employers use to identify
                        and contact you.
                      </p>
                    </div>
                  </div>

                  <div className="form-grid">
                    <div className="field">
                      <label htmlFor="full_name">
                        Full name <span>*</span>
                      </label>
                      <input
                        id="full_name"
                        name="full_name"
                        value={form.full_name}
                        onChange={handleChange}
                        placeholder="Enter your full name"
                        required
                        maxLength={150}
                      />
                    </div>

                    <div className="field">
                      <label htmlFor="email">
                        Email address <span>*</span>
                      </label>
                      <input
                        id="email"
                        name="email"
                        type="email"
                        value={form.email}
                        onChange={handleChange}
                        placeholder="you@example.com"
                        required
                      />
                    </div>

                    <div className="field">
                      <label htmlFor="phone">
                        Phone number
                      </label>
                      <input
                        id="phone"
                        name="phone"
                        type="tel"
                        value={form.phone ?? ''}
                        onChange={handleChange}
                        placeholder="+91 98765 43210"
                      />
                    </div>

                    <div className="field">
                      <label htmlFor="location">
                        Location
                      </label>
                      <input
                        id="location"
                        name="location"
                        value={form.location ?? ''}
                        onChange={handleChange}
                        placeholder="City, Country"
                      />
                    </div>
                  </div>
                </div>

                <div className="form-card">
                  <div className="section-heading">
                    <div className="section-icon">02</div>
                    <div>
                      <h2>Professional identity</h2>
                      <p>
                        Introduce yourself and communicate
                        your professional strengths.
                      </p>
                    </div>
                  </div>

                  <div className="field">
                    <label htmlFor="headline">
                      Professional headline
                    </label>
                    <input
                      id="headline"
                      name="headline"
                      value={form.headline ?? ''}
                      onChange={handleChange}
                      placeholder="e.g. Full Stack Developer | React | Node.js"
                      maxLength={200}
                    />
                    <small>
                      A short description of your professional
                      identity.
                    </small>
                  </div>

                  <div className="field">
                    <label htmlFor="professional_summary">
                      Professional summary
                    </label>
                    <textarea
                      id="professional_summary"
                      name="professional_summary"
                      value={form.professional_summary ?? ''}
                      onChange={handleChange}
                      placeholder="Write a brief introduction about your professional background, strengths and career goals..."
                      rows={6}
                      maxLength={5000}
                    />
                    <small>
                      Highlight your experience, skills and
                      career aspirations.
                    </small>
                  </div>
                </div>

                <div className="form-card">
                  <div className="section-heading">
                    <div className="section-icon">03</div>
                    <div>
                      <h2>Online presence</h2>
                      <p>
                        Share your professional profiles and
                        portfolio with potential employers.
                      </p>
                    </div>
                  </div>

                  <div className="field">
                    <label htmlFor="linkedin_url">
                      LinkedIn URL
                    </label>
                    <input
                      id="linkedin_url"
                      name="linkedin_url"
                      type="url"
                      value={form.linkedin_url ?? ''}
                      onChange={handleChange}
                      placeholder="https://linkedin.com/in/yourprofile"
                    />
                  </div>

                  <div className="field">
                    <label htmlFor="github_url">
                      GitHub URL
                    </label>
                    <input
                      id="github_url"
                      name="github_url"
                      type="url"
                      value={form.github_url ?? ''}
                      onChange={handleChange}
                      placeholder="https://github.com/yourusername"
                    />
                  </div>

                  <div className="field">
                    <label htmlFor="portfolio_url">
                      Portfolio URL
                    </label>
                    <input
                      id="portfolio_url"
                      name="portfolio_url"
                      type="url"
                      value={form.portfolio_url ?? ''}
                      onChange={handleChange}
                      placeholder="https://yourportfolio.com"
                    />
                  </div>
                </div>

                <div className="form-actions">
                  <p>
                    <span>*</span> Required fields
                  </p>

                  <button
                    type="submit"
                    className="save-button"
                    disabled={saving}
                  >
                    {saving
                      ? 'Saving...'
                      : profile
                        ? 'Update profile'
                        : 'Create profile'}
                  </button>
                </div>
              </form>
              {profile && <CareerData />}
            </>
          )}
        </section>
        <Jobs
          refreshToken={jobsToken}
          onOpenResumeStudio={(job) => {
            setResumeJobId(job.id)
            setResumeToken((t) => t + 1)
          }}
        />
        <SourceManagement onJobsChanged={() => setJobsToken((t) => t + 1)} />
        <ResumeStudio
          requestedJobId={resumeJobId}
          requestToken={resumeToken}
        />
      </main>

      {/* Phones: thumb-reachable bottom navigation. */}
      <nav className="bottom-nav" aria-label="Quick navigation">
        {BOTTOM_NAV.map((href) => {
          const item = NAV.find((n) => n.href === href)!
          return (
            <a key={href} href={href} className={activeHash === href ? 'active' : ''} aria-current={activeHash === href ? 'page' : undefined}>
              {item.short ?? item.label}
            </a>
          )
        })}
        <button onClick={() => setMenuOpen(true)} aria-label="More sections">More</button>
      </nav>
    </div>
  )
}

export default App
