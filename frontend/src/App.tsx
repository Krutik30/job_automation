import { useEffect, useState } from 'react'
import './App.css'
import './styles/theme.css'
import type { Job } from './api/jobs'
import ResumeStudio from './components/ResumeStudio'
import AuthScreens from './components/AuthScreens'
import { ACTIVE_BACKEND, BACKENDS, UNAUTHORIZED_EVENT } from './api/config'
import { logout, me, type User } from './api/auth'
import Account from './pages/Account'
import AdminUsers from './pages/AdminUsers'
import Operations from './pages/Operations'
import { href, navigate, useRoute, type Route } from './lib/router'
import Applications from './pages/Applications'
import CareerProfile from './pages/CareerProfile'
import Discover from './pages/Discover'
import Help from './pages/Help'
import SystemConfiguration from './pages/SystemConfiguration'
import ResumeLibrary from './pages/ResumeLibrary'
import Home from './pages/Home'
import Insights from './pages/Insights'
import InterviewStudio from './pages/InterviewStudio'
import SavedJobs from './pages/SavedJobs'
import { useOnline } from './pwa'

/** Product navigation. Source management is intentionally absent: sources
 *  are managed automatically by the backend (see docs/discovery/automated-discovery.md). */
const NAV: Array<{ route: Route; label: string; icon: string; group: 'search' | 'career' | 'system'; admin?: boolean }> = [
  { route: 'home', label: 'Home', icon: '⌂', group: 'search' },
  { route: 'discover', label: 'Discover', icon: '⌕', group: 'search' },
  { route: 'saved', label: 'Saved jobs', icon: '☆', group: 'search' },
  { route: 'applications', label: 'Applications', icon: '▤', group: 'search' },
  { route: 'resume', label: 'Resume Studio', icon: '✎', group: 'career' },
  { route: 'library', label: 'Resume Library', icon: '▦', group: 'career' },
  { route: 'interviews', label: 'Interview Studio', icon: '◎', group: 'career' },
  { route: 'profile', label: 'Career profile', icon: '◉', group: 'career' },
  { route: 'insights', label: 'Career insights', icon: '◔', group: 'career' },
  { route: 'system', label: 'System configuration', icon: '⛭', group: 'system' },
  { route: 'operations', label: 'Operations', icon: '⚙', group: 'system' },
  { route: 'users', label: 'Users', icon: '👥', group: 'system', admin: true },
  { route: 'account', label: 'Account', icon: '☺', group: 'system' },
  { route: 'help', label: 'Help', icon: '?', group: 'system' },
]
const BOTTOM: Route[] = ['home', 'discover', 'saved', 'applications']

function NavList({ route, user, onNavigate }: { route: Route; user: User; onNavigate?: () => void }) {
  return (
    <nav aria-label="Main" className="nav-list">
      {(['search', 'career', 'system'] as const).map((group) => (
        <div key={group} className="nav-group">
          <p className="nav-group-title">{group === 'search' ? 'Job search' : group === 'career' ? 'Career' : 'System'}</p>
          {NAV.filter((n) => n.group === group && (!n.admin || user.role === 'admin')).map((n) => (
            <a key={n.route} href={href(n.route)} className={`nav-link ${route === n.route ? 'active' : ''}`} aria-current={route === n.route ? 'page' : undefined} onClick={onNavigate}>
              <span className="nav-icon" aria-hidden="true">{n.icon}</span>
              {n.label}
            </a>
          ))}
        </div>
      ))}
    </nav>
  )
}

/** Session gate (Milestone 5.1): nothing of the workspace renders until
 *  this backend confirms who is signed in. Any later 401 (expired or
 *  revoked session) returns to the sign-in screen. */
function App() {
  // undefined = checking, null = signed out
  const [user, setUser] = useState<User | null | undefined>(undefined)
  useEffect(() => {
    void me().then(setUser)
    const signedOut = () => setUser(null)
    window.addEventListener(UNAUTHORIZED_EVENT, signedOut)
    return () => window.removeEventListener(UNAUTHORIZED_EVENT, signedOut)
  }, [])
  if (user === undefined) {
    return <div className="page"><p className="muted">Connecting to {ACTIVE_BACKEND.name}…</p></div>
  }
  if (user === null) {
    // Reload after sign-in so nothing from a previous session stays in memory.
    return <AuthScreens onSignedIn={() => { window.location.hash = '#/home'; window.location.reload() }} />
  }
  return <Workspace user={user} onRefresh={() => void me().then((u) => u && setUser(u))} />
}

function Workspace({ user, onRefresh }: { user: User; onRefresh: () => void }) {
  const route = useRoute()
  const online = useOnline()
  const [menuOpen, setMenuOpen] = useState(false)
  // A temporary password must be changed before anything else.
  useEffect(() => {
    if (user.must_change_password && route !== 'account') navigate('account')
  }, [user.must_change_password, route])
  async function signOut() {
    try {
      await logout()
    } finally {
      window.location.hash = '#/home'
      window.location.reload()
    }
  }
  // Job → Resume Studio hand-off (token re-triggers for the same job).
  const [resumeJobId, setResumeJobId] = useState<string | null>(null)
  const [resumeToken, setResumeToken] = useState(0)
  const openResumeFor = (jobId: string) => {
    setResumeJobId(jobId)
    setResumeToken((t) => t + 1)
    navigate('resume')
  }
  const openResume = (job: Job) => openResumeFor(job.id)

  return (
    <div className="shell">
      <a className="skip-link" href="#main">Skip to content</a>
      <aside className="rail" aria-label="Navigation">
        <a className="rail-brand" href={href('home')}>
          <span className="brand-mark" aria-hidden="true">J</span>
          <span>Job Search OS</span>
        </a>
        <NavList route={route} user={user} />
        <a className="user-chip" href={href('account')} title="Your account">
          <strong>{user.display_name || user.email}</strong>
          <span>{user.role === 'admin' ? 'Administrator' : 'Signed in'} · <button type="button" className="btn btn-ghost btn-sm" onClick={(e) => { e.preventDefault(); void signOut() }}>Sign out</button></span>
        </a>
        <a className="rail-foot backend-chip" href={href('system')} title="Active backend — open System configuration to switch">
          <span className="dot dot-ok" aria-hidden="true" /> {ACTIVE_BACKEND.name}
          {BACKENDS.length > 1 && <small> · switch</small>}
        </a>
      </aside>

      {menuOpen && (
        <div className="scrim" onClick={() => setMenuOpen(false)}>
          <div className="sheet-menu" role="dialog" aria-modal="true" aria-label="Menu" onClick={(e) => e.stopPropagation()}>
            <div className="drawer-head">
              <span className="rail-brand"><span className="brand-mark" aria-hidden="true">J</span> Job Search OS</span>
              <button className="icon-btn" aria-label="Close menu" onClick={() => setMenuOpen(false)}>×</button>
            </div>
            <NavList route={route} user={user} onNavigate={() => setMenuOpen(false)} />
            <div className="user-chip">
              <strong>{user.display_name || user.email}</strong>
              <button type="button" className="btn btn-secondary btn-sm" onClick={() => void signOut()}>Sign out</button>
            </div>
          </div>
        </div>
      )}

      <div className="shell-main">
        <header className="mobile-top">
          <a className="rail-brand" href={href('home')}><span className="brand-mark" aria-hidden="true">J</span></a>
          <strong>{NAV.find((n) => n.route === route)?.label}</strong>
          <a className="backend-chip small" href={href('system')} title="Active backend">{ACTIVE_BACKEND.name}</a>
          <button className="icon-btn" aria-label="Open menu" aria-expanded={menuOpen} onClick={() => setMenuOpen(true)}>☰</button>
        </header>
        {!online && (
          <div className="offline-banner" role="status">
            You are offline. The app shell is available, but loading jobs, saving, analysis and exports need the backend.
          </div>
        )}
        <main id="main" className={`content content-${route}`}>
          {route === 'home' && <Home onOpenResumeStudio={openResume} />}
          {route === 'discover' && <Discover onOpenResumeStudio={openResume} />}
          {route === 'saved' && <SavedJobs onOpenResumeStudio={openResume} />}
          {route === 'applications' && <Applications onOpenResumeStudio={openResumeFor} />}
          {route === 'resume' && (
            <div className="page page-wide">
              <ResumeStudio requestedJobId={resumeJobId} requestToken={resumeToken} />
            </div>
          )}
          {route === 'interviews' && <InterviewStudio />}
          {route === 'profile' && <CareerProfile />}
          {route === 'insights' && <Insights />}
          {route === 'operations' && <Operations user={user} />}
          {route === 'system' && <SystemConfiguration user={user} />}
          {route === 'library' && <ResumeLibrary onOpenResumeStudio={openResumeFor} />}
          {route === 'account' && <Account user={user} onRefresh={onRefresh} />}
          {route === 'help' && <Help isAdmin={user.role === 'admin'} />}
          {route === 'users' && (user.role === 'admin' ? <AdminUsers me={user} /> : <p className="muted">Only administrators can manage users.</p>)}
        </main>
      </div>


      <nav className="tabbar" aria-label="Quick navigation">
        {BOTTOM.map((r) => {
          const item = NAV.find((n) => n.route === r)!
          return (
            <a key={r} href={href(r)} className={route === r ? 'active' : ''} aria-current={route === r ? 'page' : undefined}>
              <span aria-hidden="true">{item.icon}</span>
              {item.label.replace(' jobs', '')}
            </a>
          )
        })}
        <button onClick={() => setMenuOpen(true)} aria-label="More sections">
          <span aria-hidden="true">☰</span>More
        </button>
      </nav>
    </div>
  )
}

export default App
