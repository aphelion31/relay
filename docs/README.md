# Relay Documentation

Central index for Relay's architecture, crate boundaries, request and webhook
flows, deployment steps, and visual assets.

## Architecture & Operations

| Document | Covers |
| --- | --- |
| [ARCHITECTURE.md](ARCHITECTURE.md) | System boundaries, invariants, and the request topology |
| [01.OVERVIEW.md](architectures/01.OVERVIEW.md) | Component matrix, middleware and auth pipeline, delivery path, architectural limits |
| [02.STRUCTURE-PROJECT.md](architectures/02.STRUCTURE-PROJECT.md) | Directory layout, crate versions and boundaries, PostgreSQL schema topology, key environment variables |
| [03.PROVIDERS-COMPAT.md](architectures/03.PROVIDERS-COMPAT.md) | DOKU SNAP and Midtrans flows, notification mapping, forward headers, adding a provider |
| [04.DEPLOY.md](architectures/04.DEPLOY.md) | Bun operations, local Compose, the VPS stack in `docker/vps/`, path prefix, the VPS-side build, tests, legacy DOKU import, backups |

## Git & Release Workflow

| Document | Covers |
| --- | --- |
| [01.GIT-COMMIT.md](github/01.GIT-COMMIT.md) | Conventional Commit rules and the `commit-msg` check |
| [02.GIT-BRANCH.md](github/02.GIT-BRANCH.md) | `develop`, `master`, `RLY-NNN/<type>-*` branches, release and hotfix |
| [03.GIT-PR-FLOW.md](github/03.GIT-PR-FLOW.md) | PR flow (`RLY-NNN` to `develop`, then `release/X.Y.Z` to `master`), CI and versioning |

## Media & Brand

- **Brand mark**: [`brand/relay-mark.svg`](brand/relay-mark.svg), the copperplate squircle logo in the Axiom team style: olive `#65701F` field, ivory `#F5EFE4`, ink `#0A0A0A`. One signal swings around a planet and leaves as three, one notification relayed to many destinations. The dashboard theme in `apps/web/static/app.css` takes its primary colour from it, and `apps/web/static/relay-mark.svg` is the same mark without the engraved texture, used as the favicon.
- **Screenshots**: [`screenshots/`](screenshots) holds light and dark captures of Aktivitas, event detail, Website tujuan and Integrasi (`<page>-light.png` and `<page>-dark.png`), taken from the demo data described in the README. The demo video and its WebP preview are attached to the `readme-assets` release, not stored in the repository.
