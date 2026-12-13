# AGENTS.md

Guidance for AI agents working in this repository.

## What this is

Relay is a Rust binary that receives DOKU SNAP and Midtrans payment
notifications, verifies them, records them in SQLite, and forwards the original
body to each active destination website. The dashboard is server-rendered with
HTMX and Basecoat UI. The design contract is
[docs/superpowers/specs/2026-12-13-relay-design.md](docs/superpowers/specs/2026-12-13-relay-design.md).

## Layout

| Crate | Path | Role |
| --- | --- | --- |
| `relay-server` (bin `relay`) | `apps/server` | Config, webhook routes, JSON admin API, composition |
| `relay-web` | `apps/web` | Server-rendered HTMX dashboard (stub today) |
| `relay-core` | `packages/core` | Channels, SQLite store, delivery workers, destination credentials |
| `relay-doku` | `packages/doku` | DOKU SNAP signatures and B2B token, pure |
| `relay-midtrans` | `packages/midtrans` | Midtrans notification and SHA-512 signature, pure |

Dependency direction: `apps/server` depends on `apps/web`, `packages/core`,
`packages/doku` and `packages/midtrans`. `apps/web` depends on `packages/core`.
The protocol packages never import `relay-core`.

## Required docs

Read the matching doc before editing in that area.

| Task | Read first |
| --- | --- |
| Structure, crates, request paths | `docs/ARCHITECTURE.md`, `docs/architectures/01.STRUCTURE-PROJECT.md` |
| DOKU or Midtrans behavior, headers, new provider | `docs/architectures/02.PROVIDERS.md` |
| Container, volume, reverse proxy, backups | `docs/architectures/03.DEPLOY.md` |
| Commits, branches, PRs, releases | `docs/github/01.GIT-COMMIT.md`, `docs/github/02.GIT-BRANCH.md`, `docs/github/03.GIT-PR-FLOW.md` |

## Non-negotiables

- **Protocol packages do no I/O and never import `relay-core`.** The mapping to
  `relay_core::Incoming` lives in `apps/server/src/routes/`.
- **`apps/web` never talks to SQLite except through `relay-core`.**
- **Secrets are never rendered or logged.** Admin tokens, provider secrets,
  encryption keys and destination credentials stay out of templates, logs and
  error messages.
- **Every source file gets the five-line header**: `Purpose`, `Caller`,
  `Dependencies`, `Main functions`, `Side effects`. Match the surrounding style.
- **Tests use temporary SQLite files** (`tempfile`). Never open a real
  `RELAY_DATA_DIR`.

## Database safety

Never run destructive SQL (`DROP`, `DELETE` without a `WHERE`, `TRUNCATE`,
`VACUUM INTO` over an existing file, or schema rewrites) against a real data
directory. This includes the `data/` folder, the Docker volume, and any copy of
production `*.sqlite3` files. Use a temporary database for experiments.

The schema in `packages/core/src/schema.sql` uses `CREATE ... IF NOT EXISTS`
and never drops data. Keep it that way: add columns and tables, do not rewrite
existing ones without a migration plan in the PR.

## Commands

```bash
cargo run -p relay-server                                         # local server on RELAY_BIND
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo test -p relay-doku --locked                                  # one crate
docker compose up -d --build                                       # container on 127.0.0.1:3000
curl -i http://127.0.0.1:3000/health                               # expect 204
```

Verification before claiming work is done: run the three checks above and, for
webhook or delivery changes, exercise the path with a signed fixture in a
test, not only by reading the code.

## Conventions

- Branches are `RLY-NNN/<type>-<desc>` cut from `develop`.
- Commits are Conventional Commits in English. See
  `docs/github/01.GIT-COMMIT.md`.
- Keep UI copy in Indonesian and code in English.
- No inline scripts and no CDN requests in the dashboard. Assets are vendored
  under `apps/web/static/vendor` and compiled into the binary.

## Traps worth knowing

- **Midtrans signs with two keys.** The production key is tried first. A
  notification that matches neither key returns 401 and is not stored.
- **DOKU signatures cover the exact path.** The forwarded `x-signature` is
  computed for the destination path, so changing a destination URL changes the
  signature.
- **The retry counter resets on manual retry.** `Store::retry` sets
  `cycle_attempts` back to 0, so a manual retry gets four new attempts.
- **Payload erasure keeps metadata.** After retention, `body`, `amount` and
  `customer` are cleared. Delivery history and deduplication remain.
- **The DOKU timestamp window is asymmetric.** Timestamps up to 300 seconds in
  the future are accepted, and older ones are rejected after
  `RELAY_CALLBACK_MAX_AGE_SECONDS`.
- **`RELAY_BIND` defaults to loopback.** The Docker image overrides it to
  `0.0.0.0:3000` inside the container. Compose publishes it on `127.0.0.1` only.
