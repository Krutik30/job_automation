import {
  useCallback,
  useEffect,
  useState,
  type ChangeEvent,
  type FormEvent,
} from 'react'
import { getProfile, createProfile, updateProfile } from '../api/client'
import type { UserProfile, ProfileInput, ProfileRequest } from '../types/profile'
import CareerData from '../components/CareerData'
import CareerLibrary from '../components/CareerLibrary'
import ResumeBlueprints from '../components/ResumeBlueprints'
import ResumeImport from '../components/ResumeImport'
import HelpLink from '../help/HelpLink'
import SemanticSearch from '../components/SemanticSearch'

/** Career Profile page: personal details + career records (experience,
 *  projects, skills, education, certifications, evidence). Logic moved
 *  unchanged from the former single-page App. */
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

export default function CareerProfile() {
  const [profile, setProfile] = useState<UserProfile | null>(null)
  const [form, setForm] = useState<ProfileInput>(emptyForm)
  const [loading, setLoading] = useState(true)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [success, setSuccess] = useState(false)
  /** Bumped after a resume import saves records, to reload career data. */
  const [importVersion, setImportVersion] = useState(0)

  /** quiet: refresh after a resume import without replacing the page by
   *  the loading state (keeps the import review on screen). */
  const loadProfile = useCallback(async (quiet = false) => {
    if (!quiet) setLoading(true)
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
        <section className="dashboard profile-dashboard page" id="profile">
          <div className="page-heading">
            <div>
              <p className="eyebrow">YOUR CAREER WORKSPACE</p>
              <h1>My Profile</h1>
              <p className="subtitle">
                Manage your personal information and professional
                identity in one place. <HelpLink article="master-profile">How the profile is used</HelpLink>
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

              <details className="form-card onboarding-import" open={!profile}>
                <summary>
                  <strong>{profile ? 'Import records from an existing resume' : 'Start quickly: import your existing resume'}</strong>
                  <span className="muted"> — review each record before it is added to your profile</span>
                </summary>
                <ResumeImport onApplied={() => { void loadProfile(true); setImportVersion(v => v + 1) }} />
              </details>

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
              {profile && <SemanticSearch types={['contribution', 'project']} placeholder="Find evidence, e.g. projects where I improved backend performance" />}
              {profile && <CareerLibrary key={`library-${importVersion}`} />}
              {profile && <ResumeBlueprints key={`blueprints-${importVersion}`} />}
              {profile && <CareerData key={importVersion} />}
            </>
          )}
        </section>
  )
}
