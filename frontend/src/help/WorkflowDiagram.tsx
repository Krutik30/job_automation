import { useState } from 'react'
import type { WorkflowNode } from './types.ts'

/**
 * Interactive workflow: a row of steps (a column on phones). Selecting a
 * step shows what happens there and links to its article. Plain buttons:
 * keyboard and screen-reader friendly, no drawing library.
 */
export default function WorkflowDiagram({ nodes, onOpen }: { nodes: WorkflowNode[]; onOpen: (article: string) => void }) {
  const [active, setActive] = useState(nodes[0]?.id)
  const current = nodes.find((n) => n.id === active) ?? nodes[0]
  return (
    <figure className="help-flow" aria-label="Job search workflow">
      <ol className="help-flow-steps">
        {nodes.map((n, i) => (
          <li key={n.id}>
            <button type="button" className={`help-flow-node ${n.id === current?.id ? 'is-active' : ''}`} aria-pressed={n.id === current?.id} onClick={() => setActive(n.id)}>
              <span className="help-flow-num">{i + 1}</span>
              {n.label}
            </button>
          </li>
        ))}
      </ol>
      {current && (
        <figcaption className="help-flow-detail" aria-live="polite">
          <strong>{current.label}.</strong> {current.detail}{' '}
          <a href={`#/help/${current.article}`} onClick={(e) => { e.preventDefault(); onOpen(current.article) }}>Read more</a>
        </figcaption>
      )}
    </figure>
  )
}
