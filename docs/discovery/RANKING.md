# Ranking methodology

Ranking is rules-based and explainable; AI is optional and never required.
A score is **not** a probability of being hired.

## Relevance at discovery (`profiles::ProfileCriteria`)

- **Title:** every word of a wanted title (or alternative title) must appear
  in the job title. Versioned synonym rules (`jobs/synonyms.rs`,
  `RULES_VERSION` 1) also accept: SDE / SWE / Software Developer → Software
  Engineer; Server-side / Back-end → Backend; Full Stack / Full-stack →
  Fullstack; Developer / Programmer → Engineer; Sr / Jr → Senior / Junior.
  Similar titles do not imply identical responsibilities: synonyms affect
  matching and ranking, never deduplication.
- **Keywords / phrases**, **employment type**, **experience range**,
  **salary** (same currency only), **preferred companies**.
- **Show-all policy:** discovery cycles keep every job that passes hard
  filters; soft mismatches are recorded (`matched_terms.mismatches`) and lower
  the rank instead of hiding the job.
- **Hard exclusions** (excluded companies and keywords, maximum age) always
  remove a posting.

## Job Fit Score (`jobs/fit.rs`)

Skills (demonstrated > listed; learning never counts), title and seniority,
experience, domain, location and work mode, with a breakdown shown per job.
Labels: 75–100 Strong, 55–74 Good, 35–54 Stretch, 0–34 Weak.

## Matching v3: evidence, coverage, uncertainty

Kept separate from each other and from the score:

| Concept | Where | Meaning |
|---|---|---|
| Hard eligibility | discovery filters (exclusions, freshness, scope / India eligibility) | removes postings; everything else stays visible (show-all) |
| Relevance | Job Fit Score | weighted components; not a hiring probability |
| Evidence class per skill | `SkillAssessment.evidence_class` | strong (used in a saved experience/project, with links) · partial (listed only) · transferable (related skill; never counted) · learning (never counted) · missing (never claimed) · unverified (not assessed) |
| Evidence coverage | `FitAnalysis.evidence_coverage` | share of required skills with strong evidence |
| Uncertainty | `FitAnalysis.uncertainty` | the posting's unresolved dimensions; explains, never lowers the score |

Only approved records are loaded, so pending AI wording or unreviewed import
proposals never count as evidence. Resume Readiness remains a separate
measure of one resume version.

## Ordering in Discover

`match` sort: fit tier, then score, then freshness (posted date or first
seen). Region and scope filter the list; they do not change scores.

Configurable synonyms: per search profile ("Alternative titles"). The
built-in table is code reviewed with the version number above.
