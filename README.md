<div align="center">

<img src="apps/web/static/relay-mark.svg" alt="Relay" width="128">

# Relay

<p>
  <strong>Satu pintu untuk notifikasi pembayaran DOKU SNAP dan Midtrans, diverifikasi lalu diteruskan ke setiap website tujuan.</strong><br>
  One compiled Rust binary (Axum + Tokio + SQLx/PostgreSQL) with an HTMX + Basecoat dashboard, one PostgreSQL schema per channel, and AES-256-GCM sealed destination credentials.
</p>

<p>
  <a href="https://github.com/aphelion31/relay/actions/workflows/ci.yml"><img src="https://github.com/aphelion31/relay/actions/workflows/ci.yml/badge.svg?branch=develop" alt="CI"></a>
  <a href="https://github.com/aphelion31/relay/releases/latest"><img src="https://img.shields.io/github/v/release/aphelion31/relay?style=flat-square&amp;logo=github" alt="Release"></a>
  <a href="https://github.com/aphelion31/relay/commits/develop"><img src="https://img.shields.io/github/last-commit/aphelion31/relay/develop?style=flat-square&amp;logo=github" alt="Last Commit"></a>
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/backend-Rust%20(Axum%20%2B%20Tokio)-orange?style=flat-square&amp;logo=rust" alt="Rust"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-lightgrey?style=flat-square" alt="License"></a>
</p>

</div>

<div align="center">

  <a href="https://github.com/aphelion31/relay/releases/download/readme-assets/relay-demo.mp4">
    <img src="https://github.com/aphelion31/relay/releases/download/readme-assets/relay-demo.webp" alt="Relay demo: Aktivitas, event detail, Website tujuan, Integrasi and dark mode" width="900">
  </a>

  <p><em>Relay demo with fake data, about 17 seconds. Click the preview to watch the full 1280×800 MP4.</em></p>

</div>

> **Note:** Relay replaces two legacy services with one binary:
> - **`forwader-midtrans`** (Go, Gin, GORM): the Midtrans handling is ported to [`packages/midtrans`](packages/midtrans) and [`apps/server/src/routes/midtrans.rs`](apps/server/src/routes/midtrans.rs), mounted at `/webhooks/midtrans`.
> - **`doku-forward-payment-axum`** (Rust, Axum, SQLite): the DOKU SNAP handling is ported to [`packages/doku`](packages/doku), [`packages/core`](packages/core) and [`apps/server/src/routes/doku.rs`](apps/server/src/routes/doku.rs). Its SQLite files can be imported with [`scripts/migrate-sqlite-to-pg.py`](scripts/migrate-sqlite-to-pg.py).
>
> Relay is not affiliated with DOKU or Midtrans. The dashboard UI copy is in Indonesian, the code and docs are in English. The dashboard uses [Basecoat UI](https://basecoatui.com) and [HTMX](https://htmx.org), both vendored under `apps/web/static/vendor` and compiled into the binary.

---

<div align="center">

## Quick Start

</div>

### Docker Compose

Runs the `relay-axum` image with a `postgres:17-alpine` service. The relay publishes on `127.0.0.1` only.

```bash
cp .env.example .env
# Fill RELAY_ADMIN_TOKEN and every *_ENCRYPTION_KEY first, for example with: openssl rand -hex 32
bun up                     # or: docker compose up --build --detach
bun logs                   # follow the stack logs
curl -i http://127.0.0.1:3000/health   # expect 204 when RELAY_BIND is the default
```

Open the dashboard at `http://127.0.0.1:3000/sign-in` and paste `RELAY_ADMIN_TOKEN`.

### From Source

Requires Rust (edition 2024) and a PostgreSQL server for the channel schemas. Use a throwaway database for experiments.

```bash
export DATABASE_URL=postgres://relay:change-me@127.0.0.1:5432/relay
export RELAY_ADMIN_TOKEN=$(openssl rand -hex 32)
# Add a channel, for example Midtrans Sandbox (see Configuration)
export MIDTRANS_SANDBOX_SERVER_KEY=...
export MIDTRANS_SANDBOX_ENCRYPTION_KEY=$(openssl rand -hex 32)

cargo run -p relay-server  # dashboard and webhooks on RELAY_BIND, default 127.0.0.1:3000
```

A channel starts only when all of its variables are set. A partial set stops the server at startup.

---

<div align="center">

## Features

</div>

- **Verifikasi notifikasi.** DOKU SNAP HMAC signatures with the callback timestamp window, and Midtrans SHA-512 `signature_key` checks against the production key first, then the sandbox key.
- **Penerusan utuh.** The original request body is forwarded to every active destination, with the destination's headers and bearer token.
- **Retry dan riwayat.** Each delivery keeps its attempts, next retry time and error. A manual retry from the dashboard starts a new cycle of attempts.
- **Penyimpanan per channel.** Each provider and mode (for example DOKU Sandbox and Midtrans Production) owns one PostgreSQL schema, one encryption key and its own destination list.
- **Kredensial tersegel.** Destination Bearer tokens and header values are sealed with AES-256-GCM. Secrets never appear in templates, logs or error messages.
- **Retensi payload.** After `RELAY_RETENTION_DAYS`, the body, amount and customer are erased. Delivery history and deduplication stay.
- **Dashboard HTMX.** Aktivitas, event detail, Website tujuan and Integrasi pages, with light and dark mode, rendered on the server. Sign in with the admin token or use it as a Bearer token for the JSON API.
- **Integrasi.** The Integrasi page lists the webhook URLs to paste into each provider, plus the API reference for the JSON admin API.
- **Satu origin.** Webhooks, `/api` and the dashboard share one listener, and an optional path prefix lets a reverse proxy mount Relay under another site.

---

<div align="center">

## Architecture

</div>

```mermaid
flowchart LR
    DOKU["DOKU SNAP"] -- "POST /webhooks/doku/{mode}/..." --> R
    MID["Midtrans"] -- "POST /webhooks/midtrans" --> R
    subgraph R["Relay (one binary)"]
        V["Verify<br/>relay-doku / relay-midtrans"] --> S["Store<br/>relay-core"]
        S --> W["Delivery workers<br/>per channel"]
        A["Dashboard + JSON API<br/>relay-web / /api"]
    end
    S --- DB[("PostgreSQL<br/>one schema per channel")]
    W -- "original body + headers" --> T1["Website tujuan 1"]
    W -- "original body + headers" --> T2["Website tujuan 2"]
    OP["Operator"] -- "HTMX, Basecoat" --> A
```

| Crate | Role | Mount |
| --- | --- | --- |
| [`apps/server`](apps/server) (`relay-server`, binary `relay`) | Config, webhook routes, JSON admin API, router composition | `/webhooks/*`, `/api/*`, `/health` |
| [`apps/web`](apps/web) (`relay-web`) | Server-rendered HTMX dashboard | `/`, `/sign-in`, `/c/{provider}/{mode}/*` |
| [`packages/core`](packages/core) (`relay-core`) | Channels, PostgreSQL store, delivery workers, credentials | library |
| [`packages/doku`](packages/doku) (`relay-doku`) | SNAP signature check and B2B access token, no I/O | library |
| [`packages/midtrans`](packages/midtrans) (`relay-midtrans`) | Midtrans parsing and SHA-512 check, no I/O | library |

Read [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) and [`docs/architectures/`](docs/architectures/) before structural changes.

---

<div align="center">

## Configuration

</div>

Copy [`.env.example`](.env.example) to `.env` and fill it in. The table lists the names, defaults and purpose only. Never commit a filled-in `.env`, and never paste real keys into issues or screenshots.

| Variable | Default | Purpose |
| --- | --- | --- |
| `RELAY_ADMIN_TOKEN` | none (required) | Admin token for the dashboard and JSON API, at least 32 visible ASCII characters |
| `RELAY_BIND` | `127.0.0.1:3000` | Listen address. The Docker image sets `0.0.0.0:3000` |
| `RELAY_PUBLIC_URL` | `http://localhost:3000` | Public URL, with the path prefix when a proxy mounts Relay under one. HTTPS is required when a Production channel exists |
| `RELAY_WEBHOOK_URL` | empty (uses `RELAY_PUBLIC_URL`) | Base URL that providers call, for example on its own domain. The Integrasi page shows it |
| `DATABASE_URL` | none (required) | PostgreSQL connection for processes started outside Compose |
| `RELAY_DB_SCHEMA_PREFIX` | empty | Optional prefix for channel schema names. Changing it starts on new, empty schemas |
| `RELAY_CALLBACK_MAX_AGE_SECONDS` | `86400` (60 to 604800) | Oldest accepted DOKU callback timestamp |
| `RELAY_TIMEOUT_SECONDS` | `10` (1 to 60) | Timeout for DNS resolution and each destination request |
| `RELAY_WORKERS_PER_CHANNEL` | `3` (1 to 12) | Parallel delivery workers per channel |
| `RELAY_RETENTION_DAYS` | `30` (1 to 365) | Days to keep the payload of a finished event |
| `DOKU_{SANDBOX,PRODUCTION}_CLIENT_ID` | none | DOKU client ID. Set the whole group for a channel, or none |
| `DOKU_{SANDBOX,PRODUCTION}_SECRET_KEY` | none | DOKU secret used for SNAP HMAC checks |
| `DOKU_{SANDBOX,PRODUCTION}_ENCRYPTION_KEY` | none | 64 hex characters for sealing destination credentials. Must differ from every other channel key |
| `DOKU_{SANDBOX,PRODUCTION}_B2B_*` | empty | Optional SNAP B2B token: DOKU public key file, merchant private and public key files, and `X-CLIENT-KEY`. Set all four together or none |
| `MIDTRANS_{SANDBOX,PRODUCTION}_SERVER_KEY` | none | Key Midtrans signs notifications with, the Signature Secret Key on current accounts |
| `MIDTRANS_{SANDBOX,PRODUCTION}_ENCRYPTION_KEY` | none | 64 hex characters. Set together with the server key |
| `POSTGRES_USER`, `POSTGRES_PASSWORD`, `POSTGRES_DB`, `RELAY_PORT` | Compose values | Used by `docker-compose.yaml` only. `POSTGRES_PASSWORD` is required there |
| `RELAY_VERSION` | `0.1.0` | Image tag used by `docker-compose.yaml` |

---

<div align="center">

## Deploy

</div>

- **Build on the VPS.** `bun run deploy:vps` (or `sh scripts/deploy-vps.sh [git-ref]`) ships the source archive to the VPS, builds the binary in Docker with capped `CARGO_BUILD_JOBS`, refuses to start when memory is short, keeps the previous binary as `relay.prev`, restarts the stack and checks health. Details are in [`docs/architectures/04.DEPLOY.md`](docs/architectures/04.DEPLOY.md). Do not run release builds on a workstation.
- **Orbit embedding.** The dashboard runs behind Orbit at `https://orbit.circleit.dev/tools/relay/`, where Orbit's SuperAdmin SSO guards it. Set `RELAY_PUBLIC_URL` to the prefixed URL so the CSRF origin check, cookie path and signed URLs match.
- **Webhooks.** Providers call `https://relay.circleit.dev/webhooks/...` directly, and the reverse proxy exposes only `/webhooks/` and `/health` on that host. Paste the URLs from the Integrasi page into each provider dashboard.
- **Operations.** `bun up`, `bun down`, `bun restart`, `bun logs` and `bun rollback` call `orc` on the VPS and `docker compose` elsewhere.

---

<div align="center">

## Screenshots

Demo data only. The screenshots use fake customers, fake references and placeholder destinations.

| Page | Light | Dark |
| --- | --- | --- |
| **Aktivitas** (`/c/{provider}/{mode}/activity`) | <a href="docs/screenshots/activity-light.png"><img src="docs/screenshots/activity-light.png" alt="Aktivitas page in light mode" width="420"></a> | <a href="docs/screenshots/activity-dark.png"><img src="docs/screenshots/activity-dark.png" alt="Aktivitas page in dark mode" width="420"></a> |
| **Detail notifikasi** (event detail and delivery attempts) | <a href="docs/screenshots/event-detail-light.png"><img src="docs/screenshots/event-detail-light.png" alt="Event detail dialog in light mode" width="420"></a> | <a href="docs/screenshots/event-detail-dark.png"><img src="docs/screenshots/event-detail-dark.png" alt="Event detail dialog in dark mode" width="420"></a> |
| **Website tujuan** (`/c/{provider}/{mode}/destinations`) | <a href="docs/screenshots/destinations-light.png"><img src="docs/screenshots/destinations-light.png" alt="Website tujuan page in light mode" width="420"></a> | <a href="docs/screenshots/destinations-dark.png"><img src="docs/screenshots/destinations-dark.png" alt="Website tujuan page in dark mode" width="420"></a> |
| **Integrasi** (`/c/{provider}/{mode}/integration`) | <a href="docs/screenshots/integration-light.png"><img src="docs/screenshots/integration-light.png" alt="Integrasi page in light mode" width="420"></a> | <a href="docs/screenshots/integration-dark.png"><img src="docs/screenshots/integration-dark.png" alt="Integrasi page in dark mode" width="420"></a> |

</div>

---

<div align="center">

## Development

</div>

Branches are `RLY-NNN/<type>-<description>` cut from `origin/develop` with `scripts/new-branch.sh`. Commits and PR titles follow Conventional Commits in English. See [`docs/github/`](docs/github/) for the full flow.

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
export RELAY_TEST_DATABASE_URL=postgres://...   # throwaway PostgreSQL 17 only
cargo test --locked --workspace
cargo build --locked -p relay-server && scripts/smoke.sh target/debug/relay
```

Tests create their own schemas and never drop a database. Never point `RELAY_TEST_DATABASE_URL` at a database that holds data. Keep protocol logic in `packages/doku` and `packages/midtrans`, and keep dashboard handlers free of SQL.

---

<div align="center">

## License

</div>

Relay is released under the [MIT License](LICENSE).
