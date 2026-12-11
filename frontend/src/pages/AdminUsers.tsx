import { useCallback, useEffect, useState, type FormEvent } from 'react'
import { createUser, issueReset, listUsers, MIN_PASSWORD, revokeUserSessions, updateUser, type User } from '../api/auth'
import { ACTIVE_BACKEND } from '../api/config'
import { relative } from '../lib/format'

/**
 * Admin → Users. Account administration only: administrators cannot open
 * another user's jobs, profile, resumes or applications from here (or
 * anywhere). No public self-registration — accounts are created here.
 */
export default function AdminUsers({ me }: { me: User }) {
  const [users, setUsers] = useState<User[]>([])
  const [error, setError] = useState('')
  const [notice, setNotice] = useState('')
  const [reset, setReset] = useState<{ email: string; link: string; expires: string } | null>(null)

  const load = useCallback(async () => {
    try {
      setUsers(await listUsers())
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not load users')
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

  async function makeReset(u: User) {
    if (!window.confirm(`Create a one-time password reset link for ${u.email}? Any earlier link stops working.`)) return
    await act(async () => {
      const r = await issueReset(u.id)
      const base = `${window.location.origin}${window.location.pathname}`
      setReset({ email: u.email, link: `${base}#/reset?token=${encodeURIComponent(r.token)}`, expires: r.expires_at })
    })
  }

  return (
    <div className="page">
      <header className="page-head">
        <div>
          <h1>Users</h1>
          <p className="muted">
            Accounts on <strong>{ACTIVE_BACKEND.name}</strong>. Each user has a private workspace; administrators manage
            accounts but cannot see other users' career data, jobs, resumes or applications.
          </p>
        </div>
      </header>
      {error && <div className="alert alert-error" role="alert"><p>{error}</p></div>}
      {notice && <div className="alert alert-success" role="status"><p>{notice}</p></div>}
      {reset && (
        <div className="alert alert-success" role="status">
          <p><strong>Reset link for {reset.email}</strong> — single use, expires {new Date(reset.expires).toLocaleTimeString()}. Share it privately; it is not shown again.</p>
          <p><code className="secret-once">{reset.link}</code></p>
          <div className="row">
            <button className="btn btn-secondary btn-sm" onClick={() => void navigator.clipboard?.writeText(reset.link)}>Copy</button>
            <button className="btn btn-ghost btn-sm" onClick={() => setReset(null)}>Done</button>
          </div>
        </div>
      )}

      <NewUser onCreate={(body) => act(() => createUser(body), `Account created for ${body.email}. They must change the temporary password at first sign-in.`)} />

      <section className="review-card">
        <h3>Accounts</h3>
        <ul className="backend-list">
          {users.map((u) => (
            <li key={u.id} className={u.enabled ? '' : 'is-disabled'}>
              <div>
                <strong>{u.display_name || u.email}</strong> {u.display_name && <span className="muted small">{u.email}</span>}
                <div className="small">
                  <span className={`tag ${u.role === 'admin' ? 'tag-new' : ''}`}>{u.role === 'admin' ? 'Admin' : 'User'}</span>{' '}
                  {!u.enabled && <span className="tag">Disabled</span>}{' '}
                  {u.must_change_password && <span className="tag">Temporary password</span>}{' '}
                  <span className="muted">Last sign-in {u.last_login_at ? relative(u.last_login_at) : 'never'}</span>
                  {u.id === me.id && <span className="muted"> · you</span>}
                </div>
              </div>
              <div className="row">
                <select
                  aria-label={`Role of ${u.email}`}
                  value={u.role}
                  onChange={(e) => void act(() => updateUser(u.id, { role: e.target.value as User['role'] }), 'Role updated.')}
                >
                  <option value="user">User</option>
                  <option value="admin">Admin</option>
                </select>
                <button
                  className="btn btn-secondary btn-sm"
                  onClick={() => {
                    const msg = u.enabled
                      ? `Disable ${u.email}? They are signed out everywhere and cannot sign in. Their data is kept.`
                      : `Enable ${u.email}?`
                    if (window.confirm(msg)) void act(() => updateUser(u.id, { enabled: !u.enabled }), u.enabled ? 'Account disabled.' : 'Account enabled.')
                  }}
                >
                  {u.enabled ? 'Disable' : 'Enable'}
                </button>
                <button className="btn btn-secondary btn-sm" onClick={() => void makeReset(u)}>Reset password</button>
                <button
                  className="btn btn-ghost btn-sm"
                  onClick={() => window.confirm(`Sign ${u.email} out on every device?`) && void act(() => revokeUserSessions(u.id), 'Sessions revoked.')}
                >
                  Sign out everywhere
                </button>
              </div>
            </li>
          ))}
        </ul>
        <p className="muted small">The last enabled administrator cannot be demoted or disabled. Accounts are never deleted here, so no one's data is lost.</p>
      </section>
    </div>
  )
}

function NewUser({ onCreate }: { onCreate: (b: { email: string; display_name?: string; password: string; role: 'admin' | 'user' }) => Promise<void> }) {
  const [email, setEmail] = useState('')
  const [name, setName] = useState('')
  const [password, setPassword] = useState('')
  const [role, setRole] = useState<'admin' | 'user'>('user')
  const [busy, setBusy] = useState(false)
  async function submit(e: FormEvent) {
    e.preventDefault()
    setBusy(true)
    await onCreate({ email: email.trim(), display_name: name.trim() || undefined, password, role })
    setBusy(false)
    setPassword('')
    setEmail('')
    setName('')
  }
  return (
    <section className="review-card">
      <h3>Add a user</h3>
      <form className="form-grid" onSubmit={submit}>
        <label className="field"><span>Email</span><input type="email" autoComplete="off" value={email} onChange={(e) => setEmail(e.target.value)} required /></label>
        <label className="field"><span>Name (optional)</span><input value={name} onChange={(e) => setName(e.target.value)} maxLength={120} /></label>
        <label className="field">
          <span>Temporary password ({MIN_PASSWORD}+ characters; they change it at first sign-in)</span>
          <input type="password" autoComplete="new-password" minLength={MIN_PASSWORD} value={password} onChange={(e) => setPassword(e.target.value)} required />
        </label>
        <label className="field">
          <span>Role</span>
          <select value={role} onChange={(e) => setRole(e.target.value as 'admin' | 'user')}>
            <option value="user">User</option>
            <option value="admin">Admin</option>
          </select>
        </label>
        <div><button className="btn btn-primary" disabled={busy || password.length < MIN_PASSWORD || !email.trim()}>{busy ? 'Creating…' : 'Create account'}</button></div>
      </form>
    </section>
  )
}
