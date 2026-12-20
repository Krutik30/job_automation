# Architecture Decision Records

Short records of decisions that shape the system. Add a new numbered file;
never rewrite an accepted decision — supersede it.

| # | Decision | Status |
|---|---|---|
| [0001](0001-oracle-canonical-database.md) | Oracle PostgreSQL is the single canonical production database | Accepted |
| [0002](0002-portable-compute-nodes.md) | AI compute nodes are stateless workers on the existing queue | Accepted |
| [0003](0003-file-storage-backends.md) | User files: database by default, filesystem volume optional, object storage later | Accepted |
| [0004](0004-no-new-infrastructure.md) | No Redis/Kafka/microservices without a demonstrated need | Accepted |
| [0005](0005-resume-onboarding.md) | Resume import feeds the existing profile tables after explicit approval | Accepted |
| [0006](0006-career-library.md) | Career Library: contributions, tracks, tags and variants as references over the profile | Accepted |
| [0007](0007-dynamic-resume-composition.md) | Job-specific career selections and blueprints drive resume composition | Accepted |
| [0008](0008-deployment-profiles-and-ai-switch.md) | Deployment profiles supply defaults; `AI_EXECUTION_ENABLED` is an environment-only hard switch | Accepted |
| [0009](0009-resume-store-and-discovery-scopes.md) | Saved, immutable resume artifacts; India / Global scopes; duplicates suggested, not merged | Accepted |
| [0010](0010-intelligence-modes-and-vectors.md) | Intelligence modes (hybrid default); optional local embeddings in PostgreSQL as hints only | Accepted |
