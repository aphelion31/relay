<div align="center">

<img src="docs/brand/relay-mark.svg" alt="Relay" width="128">

# Relay

<p>
  <strong>Payment webhook relay in one compiled Rust binary (Axum + Tokio + SQLx/PostgreSQL) that verifies DOKU SNAP and Midtrans notifications, records them, and fans the original body out to every destination website.</strong><br>
  Relay Gateway + DOKU SNAP intake + Midtrans intake + Delivery Workers + HTMX dashboard (Basecoat UI) behind one origin on <code>:3000</code> with one PostgreSQL schema per channel, AES-256-GCM sealed destination credentials, a session-cookie admin dashboard, and an optional path prefix for embedding under a reverse proxy.
</p>

[![Last Commit](https://img.shields.io/github/last-commit/aphelion31/relay/develop?style=flat-square&logo=github)](https://github.com/aphelion31/relay/commits/develop)
[![GitHub Stars](https://img.shields.io/github/stars/aphelion31/relay?style=flat-square&logo=github)](https://github.com/aphelion31/relay/stargazers)
[![Release](https://img.shields.io/github/v/release/aphelion31/relay?style=flat-square&logo=github)](https://github.com/aphelion31/relay/releases)
[![Rust](https://img.shields.io/badge/backend-Rust%20(Axum%20%2B%20Tokio)-orange?style=flat-square&logo=rust)](https://github.com/aphelion31/relay)
[![UI](https://img.shields.io/badge/UI-HTMX%20%2B%20Basecoat-65701F?style=flat-square)](docs/README.md)
[![License](https://img.shields.io/badge/license-MIT-lightgrey?style=flat-square)](LICENSE)

</div>

> **Attribution:** Relay unifies and replaces two legacy services:
> - **`forwader-midtrans`** (Go, Gin, GORM, Postgres, React): the Midtrans notification handling is ported to `packages/midtrans` and `apps/server/src/routes/midtrans.rs`, mounted at `/webhooks/midtrans`.
> - **`doku-forward-payment-axum`** (Rust, Axum, SQLite, Svelte): the DOKU SNAP handling is ported to `packages/doku`, `packages/core` and `apps/server/src/routes/doku.rs`, mounted at `/webhooks/doku/{mode}/...`. Its SQLite files are imported with [`scripts/migrate-sqlite-to-pg.py`](scripts/migrate-sqlite-to-pg.py).
> - **Dashboard UI components** come from [Basecoat UI](https://basecoatui.com) and [HTMX](https://htmx.org), vendored under `apps/web/static/vendor` and compiled into the binary.

---

<div align="center">

## Naming &amp; Philosophy

</div>

| Product | Color | Root | Meaning | Philosophy &amp; Role | Mount Path |
| --- | --- | --- | --- | --- | --- |
| <img src="docs/brand/relay-mark.svg" alt="Relay" width="24" align="absmiddle"> **Relay** | `#65701F` | Estafet dan stasiun pemancar ulang yang menerima sinyal dari satu sumber lalu meneruskannya ke banyak tujuan | Penerusan sinyal, keandalan, pengiriman ulang utuh | Satu pintu masuk untuk notifikasi pembayaran DOKU dan Midtrans. Setiap notifikasi diverifikasi, dicatat, lalu diteruskan dengan body aslinya ke setiap website tujuan (**Payment Webhook Relay**) | `/webhooks/*`, `/api/*`, `/` (embedded in Orbit under `/tools/relay/`, planned) |

---

<div align="center">

## Workspace Crates

| Crate | Role | Mount | Rust Source | Unit Tests |
| --- | --- | --- | --- | --- |
| [`apps/server`](apps/server) | `relay-server` (bin `relay`): config, webhooks, JSON admin API | `/webhooks/*`, `/api/*`, `/health` | `10` `.rs` · `2,168` LOC | 17 passed |
| [`apps/web`](apps/web) | `relay-web`: server-rendered HTMX dashboard | `/`, `/sign-in`, `/c/{provider}/{mode}/*` | `9` `.rs` · `1,754` LOC | 16 passed |
| [`packages/core`](packages/core) | `relay-core`: channels, PostgreSQL store, delivery workers, credentials | library | `6` `.rs` · `1,615` LOC | 8 passed |
| [`packages/doku`](packages/doku) | `relay-doku`: SNAP signatures and B2B token, pure | library | `4` `.rs` · `656` LOC | 3 passed |
| [`packages/midtrans`](packages/midtrans) | `relay-midtrans`: notification and SHA-512 signature, pure | library | `1` `.rs` · `127` LOC | 2 passed |
| **Full 5-Crate Workspace** | **One binary, one origin on `:3000`** | **Single origin** | **`30` `.rs` · `6,320` LOC** | **`46` passed** |

</div>

---

<div align="center">

## Quick Start

</div>

Local run with Docker Compose, which starts PostgreSQL and Relay:

```bash
cp .env.example .env
# Set POSTGRES_PASSWORD, RELAY_ADMIN_TOKEN (>= 32 visible ASCII characters) and at least one channel in .env
# Generate values with: openssl rand -hex 32
bun up
```

- **Relay dashboard:** `http://localhost:3000/` (redirects to `/sign-in`, then to the Aktivitas page of a Production channel, or of the first configured channel when no Production channel is set)
- **DOKU webhook URLs:** shown on the Integrasi page of each DOKU channel (for example `http://localhost:3000/webhooks/doku/sandbox/v1.0/debit/notify`)
- **Midtrans webhook URL:** `http://localhost:3000/webhooks/midtrans`, shown on the Integrasi page of each Midtrans channel
- **Health check:** `http://localhost:3000/health` returns `204 No Content`
- Compose runs two services. `postgres` (`postgres:17-alpine`) keeps its data in the named volume `relay-pgdata`. `axum` (container `relay-axum`) is built from [`docker/Dockerfile`](docker/Dockerfile) with the repository root as build context. It runs as a non-root user, publishes port `3000` on `127.0.0.1` only, and receives its `DATABASE_URL` from the `POSTGRES_*` values.

<details>
<summary><strong>Operations with bun</strong></summary>

The root `package.json` defines the operation scripts. Each one calls `orc` when it is installed (on the VPS) and `docker compose` otherwise.

| Command | With `orc` (VPS) | Without `orc` |
| --- | --- | --- |
| `bun up` | `orc deploy` | `docker compose up --build --detach` |
| `bun down` | `orc down` | `docker compose down` |
| `bun restart` | `orc restart` | `docker compose restart` |
| `bun logs` | `orc logs` | `docker compose logs -f --tail=<lines>`, 100 lines by default |
| `bun rollback` | `orc rollback` | Prints that `orc` exists only on the VPS, exits with 1 |
| `bun run deploy:vps` | Not used there | Builds a git ref on the VPS in Docker over SSH, swaps the binary, restarts and health-checks |

`docker/vps/package.json` holds the VPS variant of the same scripts. Its `up` runs `orc up --no-pull` and `docker compose up --detach`, without a build. The VPS stack itself is described in [04.DEPLOY.md](docs/architectures/04.DEPLOY.md).

</details>

<details>
<summary><strong>Local Bare-Metal Development &amp; Environment Variables</strong></summary>

```bash
# 1. Create the environment file. Set RELAY_ADMIN_TOKEN, DATABASE_URL and one channel
cp .env.example .env

# 2. Run the relay on 127.0.0.1:3000 (RELAY_BIND default). DATABASE_URL must point to a PostgreSQL server
cargo run -p relay-server

# 3. Check the workspace before a commit (the tests need RELAY_TEST_DATABASE_URL, see below)
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --locked --workspace
```

| Env | Default | Purpose |
| --- | --- | --- |
| `RELAY_ADMIN_TOKEN` | none, required | Admin token for the dashboard (session cookie or Bearer) and the JSON API. At least 32 visible ASCII characters. |
| `DATABASE_URL` | none, required | PostgreSQL connection. Every channel uses one schema in this database. Compose builds it from `POSTGRES_*`. |
| `RELAY_DB_SCHEMA_PREFIX` | empty | Optional prefix for the channel schema names (`<prefix><provider>_<mode>`). Up to 32 lowercase letters, digits or underscores. |
| `RELAY_BIND` | `127.0.0.1:3000` | Listen address. The Docker image sets `0.0.0.0:3000`. |
| `RELAY_PUBLIC_URL` | `http://localhost:3000` | Public origin, optionally with a path prefix such as `https://orbit.circleit.dev/tools/relay`. No query, fragment or credentials. HTTPS is required when a production channel exists. |
| `RELAY_WEBHOOK_URL` | same as `RELAY_PUBLIC_URL` | Optional base URL that providers send callbacks to, when the webhooks have their own domain such as `https://relay.circleit.dev`. Same rules as `RELAY_PUBLIC_URL`. |
| `RELAY_CALLBACK_MAX_AGE_SECONDS` | `86400` | Largest accepted age of a DOKU callback timestamp (60 to 604800). |
| `RELAY_TIMEOUT_SECONDS` | `10` | Timeout for DNS and each destination request (1 to 60). |
| `RELAY_WORKERS_PER_CHANNEL` | `3` | Delivery workers per channel (1 to 12). |
| `RELAY_RETENTION_DAYS` | `30` | Days before a finished event's payload is erased (1 to 365). |
| `DOKU_{SANDBOX,PRODUCTION}_CLIENT_ID` | none | DOKU client ID. Set with the secret and encryption key, or leave all three unset. |
| `DOKU_{SANDBOX,PRODUCTION}_SECRET_KEY` | none | DOKU secret for SNAP HMAC. Must differ between modes. |
| `DOKU_{SANDBOX,PRODUCTION}_ENCRYPTION_KEY` | none | 64 hexadecimal characters (AES-256). Must differ per channel. |
| `DOKU_{SANDBOX,PRODUCTION}_B2B_DOKU_PUBLIC_KEY_FILE` | none | Optional. PEM file with the DOKU public key. Set all four B2B variables together. |
| `DOKU_{SANDBOX,PRODUCTION}_B2B_MERCHANT_PRIVATE_KEY_FILE` | none | Optional. PEM file with the merchant private key. |
| `DOKU_{SANDBOX,PRODUCTION}_B2B_MERCHANT_PUBLIC_KEY_FILE` | none | Optional. PEM file with the merchant public key. |
| `DOKU_{SANDBOX,PRODUCTION}_B2B_CLIENT_KEY` | client ID | Optional `X-CLIENT-KEY` value for the B2B token. |
| `MIDTRANS_{SANDBOX,PRODUCTION}_SERVER_KEY` | none | The key Midtrans signs notifications with, for the SHA-512 check: the **Signature Secret Key** (Settings > Access Keys) on accounts with the new Access Keys, or the legacy Server Key on accounts that never generated a new one. A generated Server Key does not verify. Set with the encryption key, or leave both unset. |
| `MIDTRANS_{SANDBOX,PRODUCTION}_ENCRYPTION_KEY` | none | 64 hexadecimal characters (AES-256). Must differ per channel. |
| `POSTGRES_USER`, `POSTGRES_PASSWORD`, `POSTGRES_DB`, `RELAY_PORT` | `relay`, required, `db_relay`, `3000` | Compose only. The password is required. `RELAY_PORT` is the host port on `127.0.0.1`. |

</details>

---

<div align="center">

## Path Prefix &amp; Orbit Embed

</div>

`RELAY_PUBLIC_URL` may carry a path prefix when a reverse proxy serves Relay under one. The routes stay unprefixed, and the proxy strips the prefix before the request reaches Relay. Relay adds the prefix to every URL it generates: links, assets, redirects, the session cookie path and the path that DOKU signs. For example, with `RELAY_PUBLIC_URL=https://orbit.circleit.dev/tools/relay`, the DOKU signature covers `/tools/relay/webhooks/doku/...`.

`RELAY_WEBHOOK_URL` gives the provider callbacks their own domain, so the proxy in front of the dashboard is no longer in the notification path. When it is set, the Integrasi page and the admin API show webhook URLs on that domain, and the DOKU signature path follows it instead of `RELAY_PUBLIC_URL`. A DOKU callback sent to the dashboard URL then fails its signature check; Midtrans does not sign the path, so both URLs keep working for it.

The dashboard accepts the session cookie, or `Authorization: Bearer <RELAY_ADMIN_TOKEN>`. The Bearer form lets a proxy that has already checked the user pass the request through without a second sign-in.

Embedded in Orbit since Orbit v2.14.0, following the Polaris pattern. **Status: live at `https://orbit.circleit.dev/tools/relay/`.** A Midtrans-format notification signed with the configured sandbox key was accepted through that URL and recorded; a forged one got 401. A callback sent by a real provider, and the DOKU path through Orbit, have not been verified.

| Path under Orbit | Access | Note |
| --- | --- | --- |
| `/tools/relay/webhooks/*` | Public | Provider callbacks reach Relay as `/webhooks/*` after the prefix is stripped |
| `/tools/relay/health` | Public | Reaches `/health` |
| All other `/tools/relay/*` | Orbit SuperAdmin | Orbit injects the admin Bearer token |

---

<div align="center">

## Benchmarks &amp; Footprint

</div>

Measured on the current five-crate workspace and a `--release` build. The
legacy baseline is the two services this repository replaces.

### Codebase &amp; Binary Size

| Dimension | Unified 5-Crate Relay Workspace | Notes |
| --- | --- | --- |
| **Backend Rust source** | **`6,320` LOC** across **`30` `.rs` files** | `relay-server` (`2,168`) + `relay-web` (`1,754`) + `relay-core` (`1,615`) + `relay-doku` (`656`) + `relay-midtrans` (`127`) |
| **Static release binary** | Stripped, statically linked x86-64 musl build | Built on the VPS in Docker by `bun run deploy:vps`, see [04.DEPLOY.md](docs/architectures/04.DEPLOY.md). Size not re-measured after the PostgreSQL change. |
| **Container image** | `8.23 MB` (Alpine runtime, one binary) | Measured for the image in [`docker/Dockerfile`](docker/Dockerfile) |
| **Frontend &amp; embedded UI** | **Server-rendered HTML + vendored Basecoat CSS and HTMX** | Assets are compiled into the binary, no Node.js at build or run time |

### Runtime &amp; Integration Overhead

| Dimension | Legacy Two-Service Stack | Unified Relay |
| --- | --- | --- |
| **Runtime processes** | Go (Gin + GORM) API + Postgres for `forwader-midtrans`; Rust (Axum) API + SQLite for `doku-forward-payment-axum`; a React build and a Svelte build | **One `relay` process** on `:3000`, with one PostgreSQL schema per channel |
| **Deployments** | Two services, two dashboards, two sets of keys | One container, one dashboard, one set of channel keys per provider and mode |
| **Build tooling at build time** | Go toolchain, Node for React and Svelte builds, Rust toolchain | Rust toolchain only. Zero Node at build or run time. |
| **Storage** | Postgres for Midtrans, SQLite for DOKU | PostgreSQL only, one database with one schema per provider and mode |
| **Credentials at rest** | Plain settings in environment variables and the database | AES-256-GCM sealed destination credentials, one key per channel |

---

<div align="center">

## Screenshots

Captured against a running relay with throwaway sandbox credentials.

<table>
  <tr>
    <td align="center"><a href="docs/screenshots/sign-in.png"><img src="docs/screenshots/sign-in.png" alt="Relay sign-in page with the admin token field" width="440" /></a><br>Sign-in (<code>/sign-in</code>)</td>
    <td align="center"><a href="docs/screenshots/activity.png"><img src="docs/screenshots/activity.png" alt="Relay Aktivitas page listing notifications with delivery status badges" width="440" /></a><br>Aktivitas (<code>/c/{provider}/{mode}/activity</code>)</td>
  </tr>
  <tr>
    <td align="center"><a href="docs/screenshots/event-detail.png"><img src="docs/screenshots/event-detail.png" alt="Relay event detail dialog with delivery attempts and payload" width="440" /></a><br>Event detail and retry</td>
    <td align="center"><a href="docs/screenshots/destinations.png"><img src="docs/screenshots/destinations.png" alt="Relay Website tujuan table of destinations" width="440" /></a><br>Website tujuan (<code>/c/{provider}/{mode}/destinations</code>)</td>
  </tr>
  <tr>
    <td align="center"><a href="docs/screenshots/destination-form.png"><img src="docs/screenshots/destination-form.png" alt="Relay destination create and edit dialog" width="440" /></a><br>Destination form</td>
    <td align="center"><a href="docs/screenshots/integration.png"><img src="docs/screenshots/integration.png" alt="Relay Integrasi page with webhook URLs" width="440" /></a><br>Integrasi (<code>/c/{provider}/{mode}/integration</code>)</td>
  </tr>
</table>

</div>

---

## Verified Webhook Intake

Each DOKU SNAP route checks the partner ID, the callback timestamp window (up to 300 seconds in the future and no older than `RELAY_CALLBACK_MAX_AGE_SECONDS`), the HMAC-SHA512 `X-SIGNATURE` and, when B2B keys are set, the RS256 bearer token from the relay's own access-token URL. Midtrans notifications are checked with `hex(sha512(order_id + status_code + gross_amount + server_key))` in constant time. The production key is tried first, so one URL serves both modes. A notification that matches neither key is refused with 401 and is not recorded. Verified notifications are stored once per profile and identity, so repeats do not create a second event.

## Dashboard

The dashboard is server-rendered. The shared layout has one dialog root, `<div id="dialog-root">`. HTMX loads the event detail and the destination form into that root. A dialog that opens itself removes itself from the root when it closes.

The dashboard has a light and a dark theme, both built from the olive tokens in `app.css`. `theme.js` loads in the page head and sets the `dark` class on `<html>` before the first paint. Without a stored choice the page follows the system setting. The toggle in the sidebar footer stores the choice in `localStorage` under `relay-theme`.

The channel switcher lists every configured channel, by provider with Production before Sandbox. A channel exists only when its keys are set in the environment.

- **Aktivitas** lists the events of one channel with the columns Waktu, Referensi, Status pembayaran, Jumlah, Pelanggan, Pengiriman and a Detail button. The Profil column appears only when the channel has more than one profile. The external ID is not a table column. It is in the detail dialog.
- **Filters** are the search box and Status pengiriman. The Profil filter appears only when the channel has more than one profile.
- **Detail dialog** shows the event fields, including the external ID and profile, then each delivery with its attempts, last HTTP status and outcome, the payload, and the actions Kirim ulang and Hapus.

## Fan-Out Delivery &amp; Retries

Every accepted notification is queued for each active destination in the same transaction. Each request is a `POST` with the original bytes and `Content-Type: application/json`, the destination's Bearer token or custom headers, then the relay headers and the provider headers listed in [03.PROVIDERS-COMPAT.md](docs/architectures/03.PROVIDERS-COMPAT.md).

| Header | Value |
| --- | --- |
| `Authorization` | `Bearer <token>`, when the destination has a Bearer token |
| custom headers | Up to 32 names and values configured per destination |
| `X-Relay-Provider` | `doku` or `midtrans` |
| `X-Relay-Environment` | `sandbox` or `production` |
| `X-Relay-Event-Id` | ID of the recorded notification |
| `X-Relay-Delivery-Id` | Stable ID for one notification and one destination, kept across retries |
| `X-Relay-Timestamp` | Time of this attempt, RFC 3339 |

Destinations should deduplicate on `X-Relay-Delivery-Id`, store the result of processing atomically with that key, and then reply with a 2xx status. A successful attempt can still repeat when the response is lost.

Network errors, HTTP 408, 425, 429 and 5xx are retried after 30 seconds, 2 minutes and 10 minutes, for four attempts in total. Other 4xx responses are final. A final failure can be retried from the dashboard while its payload is stored and the destination is active, and a retry uses the destination's current URL and credentials.

## Sandbox / Production Isolation &amp; AES-256-GCM Credentials

Each provider and mode is a separate channel with its own PostgreSQL schema (`doku_sandbox`, `doku_production`, `midtrans_sandbox`, `midtrans_production`, with `RELAY_DB_SCHEMA_PREFIX` in front when it is set), its own encryption key and its own destination list. Destination Bearer tokens and custom header values are sealed with AES-256-GCM before they reach the database. Edits create a new revision, and the dashboard shows header names but never their values. Secrets are not logged.

## Migrating from the Legacy Services

- **Legacy env targets.** `*_WEBHOOK_URL` and `*_WEBHOOK_TOKEN` pairs, and the n8n `api_key` target, are no longer read from the environment. Create them as destinations in the dashboard instead. Use a Bearer token, or a custom header named `api_key` for n8n.
- **Midtrans keys.** `MIDTRANS_SERVER_KEY` becomes `MIDTRANS_PRODUCTION_SERVER_KEY`. `MIDTRANS_SERVER_SANDBOX_KEY` becomes `MIDTRANS_SANDBOX_SERVER_KEY`.
- **Sandbox suffix.** The `-sandbox` suffix on `order_id` is gone. The mode is now sent in the `X-Relay-Environment` header.
- **Midtrans URL.** The legacy URL `/api/v1/webhooks/midtrans` still works.
- **DOKU database files.** Import each legacy SQLite file once into its PostgreSQL channel schema with `scripts/migrate-sqlite-to-pg.py`. The steps are in [04.DEPLOY.md](docs/architectures/04.DEPLOY.md#migrating-the-legacy-doku-database).
- **Worker setting.** `RELAY_WORKERS_PER_MODE` is now `RELAY_WORKERS_PER_CHANNEL`.
- **Destination URLs.** Each destination must be HTTPS on a public domain. Private, loopback, link-local and `.local`, `.internal` or `.localhost` hosts are rejected.
- **Dropped on purpose.** The `/users` CRUD and JWT login from the Go service, and Swagger. The Go service's login had a hardcoded secret and was not used by its UI.

---

## Documentation &amp; Verification

- Full documentation index: [`docs/README.md`](docs/README.md) · Architecture: [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) · Git &amp; PR rules: [`docs/github/`](docs/github/)
- Setup repo hooks after cloning:

```bash
git config core.hooksPath .githooks
scripts/new-branch.sh feat-my-change   # cuts RLY-NNN/feat-my-change from origin/develop
```

The tests and the smoke script need a throwaway PostgreSQL 17 server. Point `RELAY_TEST_DATABASE_URL` at it. Each test creates its own schemas under a prefix unique to that test, and no test drops a schema or a database. Use a server you can delete afterwards, and never a server that holds data.

Verified across all 5 crates:

```bash
export RELAY_TEST_DATABASE_URL=postgres://postgres:password@127.0.0.1:5432/postgres
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --locked --workspace  # 46 passed, 0 failed
cargo build --locked -p relay-server
scripts/smoke.sh target/debug/relay   # starts a relay and checks webhooks, the dashboard and CSP
```

## License &amp; Credits

Relay is licensed under **MIT** (see [`LICENSE`](LICENSE)). The vendored Basecoat UI and HTMX files keep their own upstream licences. Their package metadata was not checked for this document, so no licence name is stated for them here.

The Integrasi page embeds a pinned Scalar API reference and serves its channel-specific OpenAPI document at `/c/{provider}/{mode}/integration/openapi.json`. Both require dashboard authentication. The reference loads JavaScript from jsDelivr.
