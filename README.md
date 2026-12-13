<div align="center">

<img src="docs/brand/relay-mark.svg" alt="Relay" width="128">

# Relay

<p>
  <strong>One compiled Rust binary (Axum + Tokio + SQLx/SQLite) that receives DOKU SNAP and Midtrans payment notifications, verifies signatures, records them, and fans the original body out to every destination website with retries, behind one origin with a server-rendered HTMX + Basecoat UI dashboard.</strong>
</p>

[![Last Commit](https://img.shields.io/github/last-commit/aphelion31/relay/develop?style=flat-square&logo=github)](https://github.com/aphelion31/relay/commits/develop)
[![Release](https://img.shields.io/github/v/release/aphelion31/relay?style=flat-square&logo=github)](https://github.com/aphelion31/relay/releases)
[![Rust](https://img.shields.io/badge/backend-Rust%20(Axum%20%2B%20Tokio)-orange?style=flat-square&logo=rust)](https://github.com/aphelion31/relay)
[![UI](https://img.shields.io/badge/UI-HTMX%20%2B%20Basecoat-2E9B78?style=flat-square)](https://basecoatui.com)
[![License](https://img.shields.io/badge/license-MIT-lightgrey?style=flat-square)](LICENSE)

</div>

> **Attribution:** Relay unifies and replaces two services:
> - **`forwader-midtrans`** (Go, Gin, GORM, Postgres, React). Its Midtrans notification handling is ported to `packages/midtrans` and `apps/server/src/routes/midtrans.rs`.
> - **`doku-forward-payment-axum`** (Rust, Axum, SQLite, Svelte). Its DOKU SNAP handling is ported to `packages/doku`, `packages/core` and `apps/server/src/routes/doku.rs`.
>
> UI components come from [Basecoat UI](https://basecoatui.com), vendored under `apps/web/static/vendor`, and [HTMX](https://htmx.org), also vendored there.

---

<div align="center">

## Naming &amp; Philosophy

</div>

| Product | Meaning | Philosophy &amp; Role |
| --- | --- | --- |
| **Relay** | Estafet / stasiun pemancar ulang: menerima sinyal dari satu sumber lalu meneruskannya utuh ke banyak tujuan. | Satu pintu masuk untuk notifikasi pembayaran dari DOKU dan Midtrans, yang meneruskan body asli ke setiap website tujuan dengan retry dan jejak pengiriman. |

---

<div align="center">

## Workspace Crates

| Path | Crate | Role | Rust source | Tests |
| --- | --- | --- | --- | --- |
| [`apps/server`](apps/server) | `relay-server` (bin `relay`) | Config, webhook routes, JSON admin API, composition | {{LOC:relay-server}} | {{TESTS:relay-server}} |
| [`apps/web`](apps/web) | `relay-web` | Server-rendered HTMX dashboard | {{LOC:relay-web}} | {{TESTS:relay-web}} |
| [`packages/core`](packages/core) | `relay-core` | Channels, SQLite store, delivery workers, destination credentials | {{LOC:relay-core}} | {{TESTS:relay-core}} |
| [`packages/doku`](packages/doku) | `relay-doku` | DOKU SNAP signatures and B2B token (pure, no I/O) | {{LOC:relay-doku}} | {{TESTS:relay-doku}} |
| [`packages/midtrans`](packages/midtrans) | `relay-midtrans` | Midtrans notification and SHA-512 signature (pure, no I/O) | {{LOC:relay-midtrans}} | {{TESTS:relay-midtrans}} |

</div>

---

## Architecture

```mermaid
flowchart LR
    DOKU["DOKU SNAP"] -->|webhook| WH["Webhook routes"]
    MT["Midtrans"] -->|webhook| WH
    WH --> V{"Verify<br/>signature and input"}
    V -->|invalid| REJ["401 / 400"]
    V -->|valid| CS[("Channel store<br/>SQLite per provider and mode")]
    CS --> DW["Delivery workers<br/>per channel"]
    DW -->|"POST original body"| D1["Destination website"]
    DW -->|"POST original body"| D2["Destination website"]
    ADM["Admin"] --> DASH["Dashboard<br/>HTMX + Basecoat"]
    ADM --> API["JSON API<br/>Bearer admin token"]
    DASH --> CS
    API --> CS
```

## Features

- Receives DOKU SNAP callbacks (Virtual Account v1 and v1.1, Direct Debit, QRIS MPM) and Midtrans HTTP notifications.
- Verifies each notification before it is stored: SNAP HMAC for DOKU, SHA-512 `signature_key` for Midtrans.
- Optional DOKU B2B access-token URL. When configured, the relay also checks the RS256 bearer token on Virtual Account, v1.1 and QRIS callbacks.
- One SQLite file per provider and mode, so Sandbox and Production never share data or history.
- Duplicate notifications are recorded once per profile and identity.
- Forwards the original request body to every active destination with its own Bearer token and custom headers. Credentials are encrypted with AES-256-GCM.
- Retries network errors, 408, 425, 429 and 5xx, with manual retry for failed deliveries.
- Server-rendered dashboard with channel switcher, activity table, destination management and integration URLs.
- Retention: payloads are erased after `RELAY_RETENTION_DAYS`. Delivery history and deduplication records stay.

## Layout tree

```text
relay/
├── Cargo.toml                 workspace, shared dependency versions
├── apps/
│   ├── server/                bin `relay`, lib `relay_server`
│   │   ├── src/main.rs        entry
│   │   ├── src/lib.rs         from_env, router composition
│   │   ├── src/config.rs      settings and env helpers
│   │   ├── src/routes/api.rs      JSON admin API
│   │   ├── src/routes/doku.rs     DOKU webhooks and B2B token
│   │   ├── src/routes/midtrans.rs Midtrans webhook
│   │   └── tests/             integration tests (temporary databases)
│   └── web/                   lib `relay_web`: HTMX dashboard
│       ├── src/               handlers and view models
│       ├── templates/         Askama templates
│       └── static/            app.css, app.js, vendor/
├── packages/
│   ├── core/                  `relay-core`: Relay, Channel, Store, worker, target
│   ├── doku/                  `relay-doku`: SNAP signature and B2B token
│   └── midtrans/              `relay-midtrans`: notification and signature
├── docker/                    Dockerfile
├── docs/                      ARCHITECTURE.md, architectures/, github/
├── scripts/                   smoke.sh end-to-end check against a built binary
├── docker-compose.yaml
└── .env.example
```

## Quick start

Requirements: a stable Rust toolchain with edition 2024 support, and `openssl` for generating keys.

```sh
cp .env.example .env
```

Set `RELAY_ADMIN_TOKEN` and the channel variables in `.env`. Generate each secret with:

```sh
openssl rand -hex 32
```

Use the output of that command for the admin token (at least 32 visible ASCII characters) and for every `*_ENCRYPTION_KEY` (64 hexadecimal characters, different for each channel).

Start the server:

```sh
cargo run -p relay-server
```

Open <http://127.0.0.1:3000>, enter the admin token, pick a channel, and add a destination. The dashboard is compiled into the binary, so no Node step is needed.

With Docker, the compose file builds the image from the repository root and publishes port 3000 on `127.0.0.1` only:

```sh
docker compose up -d --build
```

## HTTP surface

| Route | Auth | Purpose |
| --- | --- | --- |
| `GET /health` | none | Returns 204 when the process is serving requests. |
| `POST /webhooks/doku/{mode}/v1.0/access-token/b2b` | DOKU RSA signature | DOKU B2B token URL (only when B2B keys are set). |
| `POST /webhooks/doku/{mode}/v1/transfer-va/payment` | SNAP HMAC, plus B2B bearer when enabled | Virtual Account notification, v1. |
| `POST /webhooks/doku/{mode}/v1.1/transfer-va/payment` | SNAP HMAC, plus B2B bearer when enabled | Virtual Account notification, v1.1. |
| `POST /webhooks/doku/{mode}/v1.0/debit/notify` | SNAP HMAC | Direct Debit and e-wallet notification. |
| `POST /webhooks/doku/{mode}/v1.0/qr/qr-mpm-notify` | SNAP HMAC, plus B2B bearer when enabled | QRIS MPM notification. |
| `POST /webhooks/midtrans` | SHA-512 `signature_key` | Midtrans HTTP notification, both modes. |
| `POST /api/v1/webhooks/midtrans` | SHA-512 `signature_key` | Same handler, the legacy Midtrans URL. |
| `GET /api/channels` | `Authorization: Bearer <admin token>` | Lists channels and their public webhook URLs. |
| `/api/{provider}/{mode}/destinations` | Bearer admin token | List and create destinations. |
| `/api/{provider}/{mode}/destinations/{id}` | Bearer admin token | Update a destination. |
| `/api/{provider}/{mode}/events` | Bearer admin token | List events, or delete all events. |
| `/api/{provider}/{mode}/events/{id}` | Bearer admin token | Read or delete one event. |
| `POST /api/{provider}/{mode}/deliveries/{id}/retry` | Bearer admin token | Requeue a failed delivery. |
| `/`, `/sign-in`, `/c/{provider}/{mode}/...`, `/static/*` | Session cookie | Dashboard. |

`{mode}` is `sandbox` or `production`. `{provider}` is `doku` or `midtrans`.

## Destination contract

Each forwarded request is a `POST` with the original notification bytes and `Content-Type: application/json`. The destination's own credentials come first, then the relay headers, then the provider headers.

| Header | Value |
| --- | --- |
| `Authorization` | `Bearer <token>`, when the destination has a Bearer token |
| custom headers | Up to 32 names and values configured per destination |
| `X-Relay-Provider` | `doku` or `midtrans` |
| `X-Relay-Environment` | `sandbox` or `production` |
| `X-Relay-Event-Id` | ID of the recorded notification |
| `X-Relay-Delivery-Id` | Stable ID for one notification and one destination, kept across retries |
| `X-Relay-Timestamp` | Time of this attempt, RFC 3339 |

Provider headers added after these are listed in [docs/architectures/02.PROVIDERS.md](docs/architectures/02.PROVIDERS.md).

**Idempotency:** use `X-Relay-Delivery-Id` as the deduplication key before you process a payment. Store the result atomically with that key, then reply with a 2xx status. A successful attempt can still repeat if the response is lost.

**Retry schedule:** the first attempt fails with a network error, HTTP 408, 425, 429 or 5xx. The relay then retries after 30 seconds, 2 minutes and 10 minutes, which makes four attempts in total. Other 4xx responses are final. A final failure can be retried from the dashboard while its payload is still stored and the destination is active. A retry uses the destination URL and credentials that are current at the time of the retry.

## Configuration

Defaults and ranges come from `apps/server/src/config.rs`. A channel exists when all of its required variables are set. A partial set stops the server at startup.

| Variable | Default | Range or rule |
| --- | --- | --- |
| `RELAY_ADMIN_TOKEN` | none, required | At least 32 visible ASCII characters |
| `RELAY_BIND` | `127.0.0.1:3000` | Socket address. The Docker image sets `0.0.0.0:3000`. |
| `RELAY_PUBLIC_URL` | `http://localhost:3000` | HTTP(S) origin without path. HTTPS is required when any production channel exists. |
| `RELAY_DATA_DIR` | `data` | Directory, created when missing |
| `RELAY_CALLBACK_MAX_AGE_SECONDS` | `86400` | 60 to 604800 |
| `RELAY_TIMEOUT_SECONDS` | `10` | 1 to 60, applies to DNS and each destination request |
| `RELAY_WORKERS_PER_CHANNEL` | `3` | 1 to 12 |
| `RELAY_RETENTION_DAYS` | `30` | 1 to 365 |
| `DOKU_{SANDBOX,PRODUCTION}_CLIENT_ID` | none | Set with the secret and encryption key, or leave all three unset |
| `DOKU_{SANDBOX,PRODUCTION}_SECRET_KEY` | none | DOKU secret key. Must differ between modes. |
| `DOKU_{SANDBOX,PRODUCTION}_ENCRYPTION_KEY` | none | 64 hexadecimal characters, different per channel |
| `DOKU_{SANDBOX,PRODUCTION}_B2B_DOKU_PUBLIC_KEY_FILE` | none | Optional. PEM file or inline PEM. Set all four B2B variables together. |
| `DOKU_{SANDBOX,PRODUCTION}_B2B_MERCHANT_PRIVATE_KEY_FILE` | none | Optional. Merchant RSA private key. |
| `DOKU_{SANDBOX,PRODUCTION}_B2B_MERCHANT_PUBLIC_KEY_FILE` | none | Optional. Merchant RSA public key. |
| `DOKU_{SANDBOX,PRODUCTION}_B2B_CLIENT_KEY` | Client ID | Optional `X-CLIENT-KEY` value. |
| `MIDTRANS_{SANDBOX,PRODUCTION}_SERVER_KEY` | none | Set with the encryption key, or leave both unset |
| `MIDTRANS_{SANDBOX,PRODUCTION}_ENCRYPTION_KEY` | none | 64 hexadecimal characters, different per channel |

The DOKU and Midtrans encryption keys and secrets must differ between Sandbox and Production.

## Migrating from the two legacy services

- **Legacy env targets.** `*_WEBHOOK_URL` and `*_WEBHOOK_TOKEN` pairs, and the n8n `api_key` target, are no longer read from the environment. Create them as destinations in the dashboard instead. Use a Bearer token, or a custom header named `api_key` for n8n.
- **Midtrans keys.** `MIDTRANS_SERVER_KEY` becomes `MIDTRANS_PRODUCTION_SERVER_KEY`. `MIDTRANS_SERVER_SANDBOX_KEY` becomes `MIDTRANS_SANDBOX_SERVER_KEY`.
- **Sandbox suffix.** The `-sandbox` suffix on `order_id` is gone. The mode is now sent in the `X-Relay-Environment` header.
- **Midtrans URL.** The legacy URL `/api/v1/webhooks/midtrans` still works.
- **DOKU database files.** Stop the old service, back the files up, then rename `sandbox.sqlite3` to `doku-sandbox.sqlite3` and `production.sqlite3` to `doku-production.sqlite3` in `RELAY_DATA_DIR`. Keep the same encryption keys. Relay adds its new columns on first open, so destinations, history and queued deliveries carry over. Steps are in [docs/architectures/03.DEPLOY.md](docs/architectures/03.DEPLOY.md).
- **Web directory.** `RELAY_WEB_DIR` is gone. The dashboard is compiled into the binary.
- **Worker setting.** `RELAY_WORKERS_PER_MODE` is now `RELAY_WORKERS_PER_CHANNEL`.
- **Destination URLs.** Each destination must be HTTPS on a public domain. Private, loopback, link-local and `.local`, `.internal` or `.localhost` hosts are rejected.
- **Dropped on purpose.** The `/users` CRUD and JWT login from the Go service, Swagger, and Postgres. The Go service's login had a hardcoded secret and was not used by its UI.

## Verification commands

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

The same three commands run in `.github/workflows/ci.yml`.

## Documentation

| Document | Covers |
| --- | --- |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Short index and the rules that must not break |
| [docs/architectures/01.STRUCTURE-PROJECT.md](docs/architectures/01.STRUCTURE-PROJECT.md) | Crates, dependency direction, request paths |
| [docs/architectures/02.PROVIDERS.md](docs/architectures/02.PROVIDERS.md) | DOKU and Midtrans flows, forward headers, adding a provider |
| [docs/architectures/03.DEPLOY.md](docs/architectures/03.DEPLOY.md) | Container, volume, reverse proxy, health check, backups |
| [docs/github/01.GIT-COMMIT.md](docs/github/01.GIT-COMMIT.md) | Commit format |
| [docs/github/02.GIT-BRANCH.md](docs/github/02.GIT-BRANCH.md) | `RLY-NNN/*` branches |
| [docs/github/03.GIT-PR-FLOW.md](docs/github/03.GIT-PR-FLOW.md) | Pull requests, version bump, release |
| [AGENTS.md](AGENTS.md) | Guide for AI agents working in this repository |

## License

MIT. See [LICENSE](LICENSE).
