# Architecture

Short index. The details live in numbered documents under
[`architectures/`](architectures/):

| Doc                                                              | Covers                                                             |
| ---------------------------------------------------------------- | ------------------------------------------------------------------ |
| [01.STRUCTURE-PROJECT.md](architectures/01.STRUCTURE-PROJECT.md) | Folder tree, crate responsibilities, dependency direction, request paths |
| [02.PROVIDERS.md](architectures/02.PROVIDERS.md)                 | DOKU SNAP and Midtrans flows, notification mapping, forward headers, adding a provider |
| [03.DEPLOY.md](architectures/03.DEPLOY.md)                       | Container, volume, reverse proxy, health check, backups, VPS build |

Process docs (commit, branch, pull request, release) live in
[`github/`](github/):

| Doc                                            | Covers                                              |
| ---------------------------------------------- | --------------------------------------------------- |
| [01.GIT-COMMIT.md](github/01.GIT-COMMIT.md)    | Conventional Commit format                          |
| [02.GIT-BRANCH.md](github/02.GIT-BRANCH.md)    | `RLY-NNN/*` branches cut from `develop`             |
| [03.GIT-PR-FLOW.md](github/03.GIT-PR-FLOW.md)  | Pull requests, version bump, `vX.Y.Z` tag on `master` |

The design contract that these documents follow is
[docs/superpowers/specs/2026-12-13-relay-design.md](superpowers/specs/2026-12-13-relay-design.md).

## Rules that must not break

- **Protocol packages do no I/O and never import `relay-core`.**
  `packages/doku` and `packages/midtrans` take bytes and headers and return
  parsed notifications. The mapping to `relay_core::Incoming` lives in the
  route files under `apps/server/src/routes/`.
- **`apps/web` never talks to SQLite except through `relay-core`.** Dashboard
  handlers call `Relay`, `Channel` and `Store` methods. They do not open
  database files or write SQL.
- **Secrets are never rendered or logged.** Destination Bearer tokens and
  custom header values are sealed with AES-256-GCM before they reach SQLite.
  The dashboard shows only whether a token or header is set. Admin tokens,
  provider secrets and encryption keys do not appear in logs or templates.
- **Every source file carries the five-line header**: `Purpose`, `Caller`,
  `Dependencies`, `Main functions`, `Side effects`.
- **Tests use temporary databases only.** Tests create SQLite files with
  `tempfile`. No test opens `RELAY_DATA_DIR` or any file a deployment uses.

## Request paths

```text
webhook:    provider -> routes/{doku,midtrans}.rs -> relay-doku | relay-midtrans verify
            -> Channel::accept -> Store (SQLite) -> 2xx ack to provider
delivery:   worker claims job -> target::connection (DNS, public address check)
            -> POST original body with destination credentials -> Store::finish
dashboard:  browser -> apps/web handler -> Relay / Channel / Store -> HTML fragment
admin API:  client -> /api -> Bearer check -> Store -> JSON
```

## Status

The core model, the protocol packages and the webhook routes exist in the
repository. The dashboard in `apps/web` is still a stub that mounts an empty
router. Statements about dashboard pages describe the design contract and are
not yet verified against running code.
