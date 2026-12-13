# Architecture

Short index and invariants for Relay `v0.1.0`. Detailed docs live under
[`architectures/`](architectures/) and workflow rules under
[`github/`](github/):

| Doc | Covers |
| --- | --- |
| [01.OVERVIEW.md](architectures/01.OVERVIEW.md) | Component matrix, middleware and auth pipeline, delivery path, architectural limits |
| [02.STRUCTURE-PROJECT.md](architectures/02.STRUCTURE-PROJECT.md) | Directory layout, crate versions and boundaries, PostgreSQL schema topology, key environment variables |
| [03.PROVIDERS-COMPAT.md](architectures/03.PROVIDERS-COMPAT.md) | DOKU SNAP and Midtrans flows, notification mapping, forward headers, adding a provider, legacy compatibility |
| [04.DEPLOY.md](architectures/04.DEPLOY.md) | Local Compose, the VPS stack under `docker/vps/`, path prefix, health check, the VPS-side build, legacy DOKU import, backups |

Git and PR process docs live in [`github/`](github/):

| Doc | Covers |
| --- | --- |
| [01.GIT-COMMIT.md](github/01.GIT-COMMIT.md) | Conventional Commit rules and the `commit-msg` check |
| [02.GIT-BRANCH.md](github/02.GIT-BRANCH.md) | `develop`, `master`, `RLY-NNN/<type>-*` branches, release and hotfix |
| [03.GIT-PR-FLOW.md](github/03.GIT-PR-FLOW.md) | PR flow (`RLY-NNN` to `develop`, then `release/X.Y.Z` to `master`), CI and versioning |

The design contract that these documents follow is
[superpowers/specs/2026-12-13-relay-design.md](superpowers/specs/2026-12-13-relay-design.md).

## Rules that must not break

- **Protocol packages do no I/O and never import `relay-core`.** `packages/doku`
  and `packages/midtrans` take bytes and headers and return parsed
  notifications. The mapping to `relay_core::Incoming` lives in
  `apps/server/src/routes/`.
- **`apps/web` never talks to the database directly.** Dashboard handlers call
  `Relay`, `Channel` and `Store` methods. They hold no SQL and open no
  connections.
- **Secrets are never rendered or logged.** Destination Bearer tokens and
  custom header values are sealed with AES-256-GCM before they reach
  PostgreSQL. The dashboard shows only whether a token or header is set. Admin
  tokens, provider secrets and encryption keys do not appear in logs or
  templates.
- **Every source file carries the five-line header**: `Purpose`, `Caller`,
  `Dependencies`, `Main functions`, `Side effects`.
- **Tests use throwaway PostgreSQL only.** Tests read `RELAY_TEST_DATABASE_URL`,
  give each test its own schema prefix and never drop a schema. No test opens
  the database that a deployment uses.
- **Sandbox and Production never share a schema, key or history.** Each
  channel has its own schema and its own encryption key.

## System topology and request flow

```mermaid
flowchart TB
    DOKU["DOKU SNAP"] -->|"POST /webhooks/doku/{mode}/..."| Server["relay (:3000)"]
    Midtrans["Midtrans"] -->|"POST /webhooks/midtrans"| Server
    Admin["Operator browser"] -->|"HTTPS via reverse proxy"| Server
    Client["Admin API client"] -->|"Bearer admin token"| Server

    subgraph Relay["Relay process"]
        direction TB
        Webhooks["Webhook routes<br/>verify and map"] --> Store
        Dashboard["relay-web<br/>HTMX dashboard"] --> Store
        Api["JSON admin API"] --> Store
        Store[("PostgreSQL<br/>one schema per provider and mode")]
        Store --> Workers["Delivery workers<br/>per channel"]
    end

    Server --> Webhooks
    Server --> Dashboard
    Server --> Api
    Workers -->|"POST original body"| Sites["Destination websites<br/>HTTPS, public domains"]
```

## Status

The core model, the protocol packages, the webhook routes and the JSON admin
API exist in the repository. The storage layer is PostgreSQL, with one schema
per channel. The dashboard is implemented as server-rendered pages in
`apps/web`, and its per-page behaviour is described in the README.

The path prefix in `RELAY_PUBLIC_URL` is implemented. Relay is embedded in
Orbit under `/tools/relay/` since Orbit v2.14.0 and is live there. Browser-level
verification of the dashboard is not part of the current test set.

The authenticated Integrasi page serves a channel-specific OpenAPI 3.1 document at `/c/{provider}/{mode}/integration/openapi.json`. Its embedded Scalar reference loads a pinned jsDelivr asset with subresource integrity.
