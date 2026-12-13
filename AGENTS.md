# AGENTS.md

Guidance for AI agents working in this repository (`relay` v0.1.0).

## What this is

Relay is one compiled Rust binary (Axum + Tokio + SQLx/PostgreSQL) that receives
**DOKU SNAP** and **Midtrans** payment notifications, verifies them, records
them in PostgreSQL, and forwards the original body to every active destination
website. Each channel (provider and mode) keeps its state in its own schema of one
database. Its dashboard is server-rendered with HTMX and Basecoat UI, and it
replaces the Go `forwader-midtrans` service and the Rust `doku-forward-payment-axum`
service. The design contract is
[docs/superpowers/specs/2026-12-13-relay-design.md](docs/superpowers/specs/2026-12-13-relay-design.md).

### Workspace Map (5 Crates)

| Path | Version | Mode & Mount | Role |
| --- | --- | --- | --- |
| [`apps/server/`](apps/server) | `0.1.0` | Binary `relay` (`RELAY_BIND`, default `127.0.0.1:3000`) | Config (`config.rs`), webhook routes (`routes/doku.rs`, `routes/midtrans.rs`), JSON admin API (`routes/api.rs`), router composition (`lib.rs`) |
| [`apps/web/`](apps/web) | `0.1.0` | Embedded (`/`, `/sign-in`, `/c/{provider}/{mode}/*`, `/static/*`) | Server-rendered dashboard: session cookie or admin Bearer token, CSRF check, security headers, Askama templates, vendored Basecoat and HTMX |
| [`packages/core/`](packages/core) | `0.1.0` | Library (`relay-core`) | `Relay`, `Channel`, `Store` (PostgreSQL, one schema per channel, `schema.sql`), delivery worker, destination credentials and SSRF-safe connection |
| [`packages/doku/`](packages/doku) | `0.1.0` | Library (`relay-doku`) | SNAP HMAC verification, notification parsing, B2B access token. No I/O. |
| [`packages/midtrans/`](packages/midtrans) | `0.1.0` | Library (`relay-midtrans`) | Midtrans JSON parsing and SHA-512 signature check. No I/O. |
| `docker/`, `docker/vps/`, `docker-compose.yaml`, `package.json` | none | Runtime packaging and operations | Source build (`docker/Dockerfile`), prebuilt runtime (`docker/Dockerfile.prebuilt`), local Compose services `postgres` and `axum`, VPS stack (`docker/vps/`, binary bound into `alpine`), bun scripts `up`, `down`, `restart`, `logs`, `rollback` |
| `scripts/`, `.githooks/` | none | Tooling | `smoke.sh` (needs `RELAY_TEST_DATABASE_URL`), `migrate-sqlite-to-pg.py` (one-time legacy DOKU import), `new-branch.sh`, `check-branch.sh`, `check-commit-msg.sh`, pre-commit, pre-push, commit-msg hooks |
| `docs/` | none | Documentation | `ARCHITECTURE.md`, `architectures/`, `github/`, `brand/`, `superpowers/` |

## Request & Middleware Flow

Requests enter one Axum router in [`apps/server/src/lib.rs`](apps/server/src/lib.rs):

1. `DefaultBodyLimit` caps every request body at 256 KiB.
2. Routes: `GET /health` (204), DOKU webhooks under `/webhooks/doku/{mode}/...`, Midtrans webhooks at `/webhooks/midtrans` and `/api/v1/webhooks/midtrans`, the JSON admin API under `/api`, and the dashboard merged at the origin root. The routes carry no path prefix. A reverse proxy strips the prefix from `RELAY_PUBLIC_URL`.

The dashboard router in [`apps/web/src/lib.rs`](apps/web/src/lib.rs) applies, outermost first:

1. `security` adds the Content-Security-Policy, `nosniff`, `no-referrer`, and `no-store` when no handler sets a cache header.
2. `csrf` rejects state-changing requests unless `Sec-Fetch-Site` is `same-origin`. When that header is absent, the `Origin` must equal the public origin of `RELAY_PUBLIC_URL`, without its path. The `Host` header is not used.
3. `authenticate` (protected routes only) accepts `Authorization: Bearer <RELAY_ADMIN_TOKEN>` or the HMAC-signed `relay_session` cookie. Otherwise it redirects to `/sign-in`, or answers 401 with `HX-Redirect` for HTMX requests.

Read [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) and
[`docs/architectures/`](docs/architectures/) before structural changes. Keep
protocol logic in `packages/doku` and `packages/midtrans`, and keep the mapping
to `relay_core::Incoming` in `apps/server/src/routes/`.

## Non-negotiables

1. **Protocol packages do no I/O and never import `relay-core`.** `relay-doku` and `relay-midtrans` take bytes and headers and return parsed notifications.
2. **`apps/web` talks to storage only through `relay-core`.** Dashboard handlers hold no SQL and open no database connections.
3. **Bind every SQL parameter.** Always use `sqlx::query(...).bind(...)`. Never interpolate request input into SQL. Schema names come from configuration and are validated before they reach SQL.
4. **Secrets are never rendered or logged.** Admin tokens, provider secrets, encryption keys and destination credentials stay out of templates, logs and error messages. Destination Bearer tokens and header values are sealed with AES-256-GCM.
5. **Sandbox and Production stay separate.** Each channel has its own schema (`<prefix><provider>_<mode>`), encryption key and destination list. Midtrans tries the production key first.
6. **Database safety.** Never run destructive SQL (`DROP`, `DELETE` without a `WHERE`, `TRUNCATE`, or schema rewrites) against a database that holds data. This includes `DATABASE_URL`, the `relay-pgdata` volume, the `db_orbit_relay` database on `orbit-postgres`, and any copy of a legacy `*.sqlite3` file. Use a throwaway PostgreSQL server for experiments. `packages/core/src/schema.sql` creates tables with `IF NOT EXISTS`; keep it additive, and put any rewrite in a migration plan in the PR.
7. **Tests use a throwaway PostgreSQL 17 server.** They read `RELAY_TEST_DATABASE_URL`, give each test its own schema prefix derived from its temporary directory, and never drop a schema or a database. Never point a test at `DATABASE_URL` of a deployment.
8. **Every source file gets the five-line header**: `Purpose`, `Caller`, `Dependencies`, `Main functions`, `Side effects`. Match the surrounding style.
9. **Build and deploy rules.** Do not run release builds on the workstation. Build on the VPS in Docker with `bun run deploy:vps` ([`scripts/deploy-vps.sh`](scripts/deploy-vps.sh)), which caps `CARGO_BUILD_JOBS`, refuses to start when memory is short, keeps the previous binary at `/data/relay/relay.prev` and restarts the `docker/vps` stack, as described in [`docs/architectures/04.DEPLOY.md`](docs/architectures/04.DEPLOY.md).
10. **Operations use the bun scripts.** `bun up`, `bun down`, `bun restart`, `bun logs` and `bun rollback` call `orc` on the VPS and `docker compose` elsewhere.

## Commands

```bash
bun up                                                                     # local Compose: postgres and axum (orc on the VPS)
bun logs                                                                   # follows the local stack logs, 100 lines of history
cargo run -p relay-server                                                  # local server on RELAY_BIND, needs DATABASE_URL
cargo fmt --all --check                                                    # formatting
cargo clippy --workspace --all-targets --locked -- -D warnings             # lints, warnings are errors
export RELAY_TEST_DATABASE_URL=postgres://...                              # throwaway PostgreSQL 17 only
cargo test --locked --workspace                                            # unit and integration tests, need RELAY_TEST_DATABASE_URL
cargo test -p relay-doku --locked                                          # one crate
cargo build --locked -p relay-server && scripts/smoke.sh target/debug/relay  # end-to-end webhook and dashboard check
curl -i http://127.0.0.1:3000/health                                       # expect 204
scripts/new-branch.sh feat-my-change                                       # cut RLY-NNN/feat-my-change from origin/develop
```

## Traps worth knowing

- **Midtrans signs with two keys.** The production key is tried first. A notification that matches neither key returns 401 and is not stored.
- **DOKU signatures cover the exact path.** The forwarded `x-signature` is computed for the destination path, so changing a destination URL changes the signature. The signed path is the prefix from `RELAY_PUBLIC_URL` followed by the path the relay receives, so changing the prefix changes the path DOKU must sign.
- **The path prefix is in the URL, not in the routes.** Do not add the prefix to a route. Add it only where a URL is generated, a cookie path is set, or a DOKU signature is computed.
- **Changing `RELAY_DB_SCHEMA_PREFIX` changes the schemas.** The relay starts on new, empty schemas. Data in the old schemas stays there.
- **The retry counter resets on manual retry.** `Store::retry` sets `cycle_attempts` back to 0, so a manual retry gets four new attempts.
- **Payload erasure keeps metadata.** After retention, `body`, `amount` and `customer` are cleared. Delivery history and deduplication remain.
- **The DOKU timestamp window is asymmetric.** Timestamps up to 300 seconds in the future are accepted, and older ones are rejected after `RELAY_CALLBACK_MAX_AGE_SECONDS`.
- **`RELAY_BIND` defaults to loopback.** The Docker image overrides it to `0.0.0.0:3000` inside the container. Compose publishes it on `127.0.0.1` only. The VPS stack sets `0.0.0.0:20128` and publishes no port.

## Conventions

Branches are `RLY-NNN/<type>-<description>` cut from `origin/develop`
(`scripts/new-branch.sh`). Commits follow Conventional Commits in English
without AI co-author trailers (`<= 72` char subject). Both are enforced by
`.githooks/` and checked by `scripts/check-branch.sh` and
`scripts/check-commit-msg.sh`. See [`docs/github/`](docs/github/).

Rust: `cargo fmt` with the default configuration (the repository has no
`rustfmt.toml`). Keep UI copy in Indonesian and code in English. Dashboard
assets are vendored under `apps/web/static/vendor` and compiled into the
binary, with no inline scripts and no CDN requests.
