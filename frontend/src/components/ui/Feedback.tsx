import type { ReactNode } from 'react'
import './ui.css'

/** Shared feedback primitives (loading, notices, empty states, badges).
 *  New and refactored screens use these instead of ad-hoc markup so the
 *  same situation always looks and reads the same. */

export function Busy({ label }: { label: string }) {
  return <div className="ui-busy" role="status" aria-live="polite"><span className="ui-spinner" aria-hidden="true" />{label}…</div>
}

export function Notice({ kind, title, children, onRetry }: {
  kind: 'error' | 'success' | 'info' | 'warning'; title?: string; children?: ReactNode; onRetry?: () => void
}) {
  return <div className={`ui-notice ui-notice-${kind}`} role={kind === 'error' ? 'alert' : 'status'}>
    {title && <strong>{title}</strong>}
    {children && <div>{children}</div>}
    {onRetry && <button type="button" className="btn-link" onClick={onRetry}>Try again</button>}
  </div>
}

export function EmptyState({ title, children, action }: { title: string; children?: ReactNode; action?: ReactNode }) {
  return <div className="empty"><h3>{title}</h3>{children && <p>{children}</p>}{action}</div>
}

export function Badge({ tone = 'neutral', children, title }: { tone?: 'neutral' | 'ok' | 'warn' | 'bad' | 'brand'; children: ReactNode; title?: string }) {
  return <span className={`ui-badge ui-badge-${tone}`} title={title}>{children}</span>
}
