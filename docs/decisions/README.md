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
