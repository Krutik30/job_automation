import { useCallback, useEffect, useState, type FormEvent } from 'react'
import {
  changePassword,
  getAccountSettings,
  listSessions,
  logout,
  logoutAll,
  MIN_PASSWORD,
  revokeSession,
  updateAccountSettings,
  type AccountSettings,
  type Session,
  type User,
} from '../api/auth'
import { ACTIVE_BACKEND } from '../api/config'
import AiPrivacyCard from '../components/AiPrivacyCard'
import { relative, when } from '../lib/format'

/** The signed-in user's account on THIS backend: password, sessions and
 *  personal preferences. */
export default function Account({ user, onRefresh }: { user: User; onRefresh: () => void }) {
  const [sessions, setSessions] = useState<Session[]>([])
  const [settings, setSettings] = useState<AccountSettings | null>(null)
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')

  const load = useCallback(async () => {
    try {
      const [s, a] = await Promise.all([listSessions(), getAccountSettings()])
      setSessions(s)
      setSettings(a)
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load your account')
    }
  }, [])
  useEffect(() => {
    void load()
  }, [load])

  async function act(fn: () => Promise<unknown>, done?: string) {
    setError('')
    setNotice('')
    try {
      await fn()
      if (done) setNotice(done)
      await load()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Action failed')
    }
  }

  async function signOut(all: boolean) {
    if (all && !window.confirm('Sign out on every device, including this one?')) return
    try {
      await (all ? logoutAll() : logout())
    } finally {
      window.location.hash = '#/home'
      window.location.reload()
    }
  }

  const autoPrepare = settings ? settings.auto_prepare_on_interest ?? settings.auto_prepare_default : false
  return (
    <div className="page">
      <header className="page-head">
        <div>
          <h1>Account</h1>
          <p className="muted">
            {user.display_name ? `${user.display_name} · ` : ''}{user.email} · {user.role === 'admin' ? 'Administrator' : 'User'} on <strong>{ACTIVE_BACKEND.name}</strong>.
            Your jobs, profile, resumes and applications are private to you.
          </p>
        </div>
        <div className="row">
          <button className="btn btn-secondary" onClick={() => void signOut(false)}>Sign out</button>
        </div>
      </header>
      {user.must_change_password && (
        <div className="alert alert-error" role="alert"><p>You are using a temporary password. Choose a new one below.</p></div>
      )}
      {error && <div className="alert alert-error" role="alert"><p>{error}</p></div>}
      {notice && <div className="alert alert-success" role="status"><p>{notice}</p></div>}

      <PasswordCard onChanged={() => { onRefresh(); void act(async () => undefined, 'Password changed. Your other sessions were signed out.') }} onError={setError} />

      <AiPrivacyCard />

      <section className="review-card">
        <h3>Preferences</h3>
        <label className="row">
          <input
            type="checkbox"
            checked={autoPrepare}
            disabled={!settings}
            onChange={(e) => void act(() => updateAccountSettings(e.target.checked))}
          />
          Prepare an application package when I mark a job Interested
        </label>
        {settings && (
          <p className="muted small">
            {settings.auto_prepare_on_interest === null
              ? `Following the instance default (${settings.auto_prepare_default ? 'on' : 'off'}).`
              : 'Your own choice.'}{' '}
            {settings.auto_prepare_on_interest !== null && (
              <button className="btn btn-ghost btn-sm" onClick={() => void act(() => updateAccountSettings(null))}>Use the default</button>
            )}
          </p>
        )}
      </section>

      <section className="review-card">
        <h3>Sessions</h3>
        <ul className="backend-list">
          {sessions.map((s) => (
            <li key={s.id} className={s.current ? 'is-active' : ''}>
              <div>
                <strong>{describeAgent(s.user_agent)}</strong>
                <div className="muted small">
                  Signed in {when(s.created_at)} · last active {relative(s.last_seen_at)} · expires {when(s.expires_at)}
                </div>
              </div>
              {s.current ? <span className="tag tag-new">This device</span> : (
                <button className="btn btn-secondary btn-sm" onClick={() => void act(() => revokeSession(s.id), 'Session signed out.')}>Sign out</button>
              )}
            </li>
          ))}
        </ul>
        <button className="btn btn-secondary" onClick={() => void signOut(true)}>Sign out everywhere</button>
      </section>
    </div>
  )
}

function describeAgent(ua?: string | null): string {
  if (!ua) return 'Unknown device'
  const browser = /Edg\//.test(ua) ? 'Edge' : /Chrome\//.test(ua) ? 'Chrome' : /Firefox\//.test(ua) ? 'Firefox' : /Safari\//.test(ua) ? 'Safari' : 'Browser'
  const os = /Android/.test(ua) ? 'Android' : /iPhone|iPad/.test(ua) ? 'iOS' : /Windows/.test(ua) ? 'Windows' : /Mac OS/.test(ua) ? 'macOS' : /Linux/.test(ua) ? 'Linux' : ''
  return os ? `${browser} on ${os}` : browser
}

function PasswordCard({ onChanged, onError }: { onChanged: () => void; onError: (m: string) => void }) {
  const [current, setCurrent] = useState('')
  const [next, setNext] = useState('')
  const [confirm, setConfirm] = useState('')
  const [busy, setBusy] = useState(false)
  async function submit(e: FormEvent) {
    e.preventDefault()
    if (next !== confirm) return onError('The new passwords do not match.')
    setBusy(true)
    try {
      await changePassword(current, next)
      setCurrent('')
      setNext('')
      setConfirm('')
      onChanged()
    } catch (err) {
      onError(err instanceof Error ? err.message : 'Could not change the password')
    } finally {
      setBusy(false)
    }
  }
  return (
    <section className="review-card">
      <h3>Change password</h3>
      <form className="form-grid" onSubmit={submit}>
        <label className="field"><span>Current password</span><input type="password" autoComplete="current-password" value={current} onChange={(e) => setCurrent(e.target.value)} required /></label>
        <label className="field"><span>New password ({MIN_PASSWORD}+ characters)</span><input type="password" autoComplete="new-password" minLength={MIN_PASSWORD} value={next} onChange={(e) => setNext(e.target.value)} required /></label>
        <label className="field"><span>Confirm new password</span><input type="password" autoComplete="new-password" value={confirm} onChange={(e) => setConfirm(e.target.value)} required /></label>
        <div><button className="btn btn-primary" disabled={busy || next.length < MIN_PASSWORD || !current}>{busy ? 'Saving…' : 'Change password'}</button></div>
      </form>
    </section>
  )
}
