import type { ReactNode } from 'react'

/**
 * Contextual link from an application screen to a Help Centre article
 * (`#/help/<article>`). Article ids are checked by help.test.ts: every
 * HelpLink used in the source must name an existing article.
 */
export default function HelpLink({ article, children }: { article: string; children?: ReactNode }) {
  return (
    <a className="help-link" href={`#/help/${article}`} title="Open the Help Centre article">
      <span aria-hidden="true" className="help-link-icon">?</span>
      {children ?? 'Help'}
    </a>
  )
}
