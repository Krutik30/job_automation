import { useEffect, useState, type FormEvent } from 'react'
import { ACTIVE_BACKEND, API_BASE, BACKENDS, switchBackend } from '../api/config'
import { completeReset, getSetupStatus, login, MIN_PASSWORD, setup, type SetupStatus, type User } from '../api/auth'

/**
 * Sign-in gate (Milestone 5.1). Shown when this backend has no session for
 * the browser. Each backend has its own accounts: signing in here does not
 * sign you in anywhere else. Passwords go straight to the backend over the
 * request body and are never stored in the browser.
 *
 * - First run (no users yet): one-time setup with the backend's SETUP_TOKEN.
 * - `#/reset?token=…`: complete an admin-issued password reset.
 */
export default function AuthScreens({ onSignedIn }: { onSignedIn: (u: User) => void }) {
  const [status, setStatus] = useState<SetupStatus | null>(null)
  const [error, setError] = useState('')
  const resetToken = new URLSearchParams(window.location.hash.split('?')[1] ?? '').get('token')

  useEffect(() => {
    getSetupStatus()
      .then(setStatus)
      .catch((e) => setError(e instanceof Error ? e.message : 'Could not reach the backend'))
  }, [])

  return (
    <div className="modal-overlay auth-overlay">
      <div className="modal signin" role="dialog" aria-modal="true" aria-labelledby="auth-title">
        {resetToken ? (
          <ResetForm token={resetToken} />
        ) : status?.needs_setup ? (
          <SetupForm enabled={status.setup_enabled} onSignedIn={onSignedIn} />
        ) : (
          <LoginForm onSignedIn={onSignedIn} />
        )}
        {error && <p className="pipe-error" role="alert">{error}</p>}
        <div className="review-body">
          <p className="muted small">
            Backend: <strong>{ACTIVE_BACKEND.name}</strong> ({API_BASE}). Each backend has its own accounts and its own data.
          </p>
          {BACKENDS.length > 1 && (
            <div className="row">
              {BACKENDS.filter((b) => b.id !== ACTIVE_BACKEND.id).map((b) => (
                <button key={b.id} type="button" className="btn btn-ghost btn-sm" onClick={() => switchBackend(b.id)}>
                  Use {b.name} instead
                </button>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  )
}

function useSubmit() {
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState('')
  async function run(fn: () => Promise<void>) {
    setBusy(true)
    setError('')
    try {
      await fn()
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Something went wrong')
    } finally {
      setBusy(false)
    }
  }
  return { busy, error, setError, run }
}

function LoginForm({ onSignedIn }: { onSignedIn: (u: User) => void }) {
  const [email, setEmail] = useState('')
  const [password, setPassword] = useState('')
  const { busy, error, run } = useSubmit()
  function submit(e: FormEvent) {
    e.preventDefault()
    void run(async () => {
      const user = await login(email.trim(), password)
      setPassword('')
      onSignedIn(user)
    })
  }
  return (
    <form onSubmit={submit}>
      <div className="modal-head"><h2 id="auth-title">Sign in</h2></div>
      <div className="review-body">
        <label className="field">
          <span>Email</span>
          <input type="email" autoComplete="username" value={email} onChange={(e) => setEmail(e.target.value)} required />
        </label>
        <label className="field">
          <span>Password</span>
          <input type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} required />
        </label>
        {error && <p className="pipe-error" role="alert">{error}</p>}
        <button className="btn btn-primary" disabled={busy || !email.trim() || !password}>{busy ? 'Signing in…' : 'Sign in'}</button>
        <p className="muted small">Forgot your password? Ask an administrator of this backend for a reset link.</p>
      </div>
    </form>
  )
}

function SetupForm({ enabled, onSignedIn }: { enabled: boolean; onSignedIn: (u: User) => void }) {
  const [token, setToken] = useState('')
  const [email, setEmail] = useState('')
  const [name, setName] = useState('')
  const [password, setPassword] = useState('')
  const [confirm, setConfirm] = useState('')
  const { busy, error, setError, run } = useSubmit()
  function submit(e: FormEvent) {
    e.preventDefault()
    if (password !== confirm) return setError('The passwords do not match.')
    void run(async () => {
      const user = await setup({ setup_token: token.trim(), email: email.trim(), display_name: name.trim() || undefined, password })
      setPassword('')
      setConfirm('')
      setToken('')
      onSignedIn(user)
    })
  }
  return (
    <form onSubmit={submit}>
      <div className="modal-head"><h2 id="auth-title">Create the administrator</h2></div>
      <div className="review-body">
        <p className="muted">
          This backend has no accounts yet. The first account is an administrator, and all data already on this backend
          (jobs, profile, resumes, applications) is assigned to it. Other people get their own empty workspace later.
        </p>
        {!enabled && (
          <p className="pipe-error" role="alert">
            Setup is disabled: set <code>SETUP_TOKEN</code> (32+ random characters) in the backend environment and restart it.
          </p>
        )}
        <label className="field">
          <span>Setup token (from the backend's SETUP_TOKEN)</span>
          <input type="password" autoComplete="off" value={token} onChange={(e) => setToken(e.target.value)} required />
        </label>
        <label className="field"><span>Email</span><input type="email" autoComplete="username" value={email} onChange={(e) => setEmail(e.target.value)} required /></label>
        <label className="field"><span>Name (optional)</span><input value={name} onChange={(e) => setName(e.target.value)} maxLength={120} /></label>
        <label className="field">
          <span>Password (at least {MIN_PASSWORD} characters)</span>
          <input type="password" autoComplete="new-password" value={password} onChange={(e) => setPassword(e.target.value)} minLength={MIN_PASSWORD} required />
        </label>
        <label className="field"><span>Confirm password</span><input type="password" autoComplete="new-password" value={confirm} onChange={(e) => setConfirm(e.target.value)} required /></label>
        {error && <p className="pipe-error" role="alert">{error}</p>}
        <button className="btn btn-primary" disabled={busy || !enabled || password.length < MIN_PASSWORD}>{busy ? 'Creating…' : 'Create administrator'}</button>
        <p className="muted small">After setup, remove SETUP_TOKEN from the backend environment.</p>
      </div>
    </form>
  )
}

function ResetForm({ token }: { token: string }) {
  const [password, setPassword] = useState('')
  const [confirm, setConfirm] = useState('')
  const [done, setDone] = useState(false)
  const { busy, error, setError, run } = useSubmit()
  function submit(e: FormEvent) {
    e.preventDefault()
    if (password !== confirm) return setError('The passwords do not match.')
    void run(async () => {
      await completeReset(token, password)
      setPassword('')
      setConfirm('')
      setDone(true)
    })
  }
  if (done) {
    return (
      <div className="review-body">
        <div className="modal-head"><h2 id="auth-title">Password changed</h2></div>
        <p>Your password was changed and all your sessions were signed out.</p>
        <button className="btn btn-primary" onClick={() => { window.location.hash = '#/home'; window.location.reload() }}>Sign in</button>
      </div>
    )
  }
  return (
    <form onSubmit={submit}>
      <div className="modal-head"><h2 id="auth-title">Choose a new password</h2></div>
      <div className="review-body">
        <label className="field">
          <span>New password (at least {MIN_PASSWORD} characters)</span>
          <input type="password" autoComplete="new-password" value={password} onChange={(e) => setPassword(e.target.value)} minLength={MIN_PASSWORD} required />
        </label>
        <label className="field"><span>Confirm password</span><input type="password" autoComplete="new-password" value={confirm} onChange={(e) => setConfirm(e.target.value)} required /></label>
        {error && <p className="pipe-error" role="alert">{error}</p>}
        <button className="btn btn-primary" disabled={busy || password.length < MIN_PASSWORD}>{busy ? 'Saving…' : 'Set password'}</button>
        <p className="muted small">Reset links work once and expire after 60 minutes.</p>
      </div>
    </form>
  )
}
