# Relay design contract (2026-12-13)

One Rust binary that receives payment notifications from **DOKU SNAP** and
**Midtrans**, verifies them, stores them, and forwards the original body to
every active destination website. It replaces two services:

| Legacy repo | Stack | Becomes |
| --- | --- | --- |
| `forwader-midtrans` | Go (Gin, GORM, Postgres) + React | `packages/midtrans` + `apps/server/src/routes/midtrans.rs` |
| `doku-forward-payment-axum` | Rust (Axum, SQLite) + Svelte | `packages/doku` + `packages/core` + `apps/server/src/routes/doku.rs` |

Both UIs become one server-rendered dashboard: `apps/web` (HTMX + Basecoat UI).
No Node, no bundler, no SPA router.

## Layout (mirrors cmpro: apps / packages / docker / docs / scripts)

```
relay/
├── Cargo.toml                 workspace, shared dependency versions
├── apps/
│   ├── server/                bin `relay`, lib `relay_server`
│   │   ├── src/main.rs        entry
│   │   ├── src/lib.rs         from_env, router (composition only)
│   │   ├── src/config.rs      settings + env helpers
│   │   ├── src/routes/api.rs       JSON admin API (Bearer admin token)
│   │   ├── src/routes/doku.rs      DOKU webhooks, B2B token, channel setup
│   │   ├── src/routes/midtrans.rs  Midtrans webhook, channel setup
│   │   └── tests/{doku,midtrans}.rs
│   └── web/                   lib `relay_web`: HTMX dashboard
│       ├── src/               handlers, session, view models
│       ├── templates/         Askama HTML (layouts, pages, fragments)
│       └── static/            app.css, app.js, vendor/{basecoat,htmx}
├── packages/
│   ├── core/                  `relay-core`: Relay, Channel, Store, worker, target
│   ├── doku/                  `relay-doku`: SNAP signature + B2B token (pure, no I/O)
│   └── midtrans/              `relay-midtrans`: notification + SHA-512 signature (pure, no I/O)
├── docker/                    Dockerfile, compose
├── docs/                      ARCHITECTURE.md, architectures/, github/
└── scripts/
```

Dependency direction: `apps/server → apps/web → packages/core`, and
`apps/server → packages/{doku,midtrans}`. Protocol packages never import
`relay-core`; the mapping to `relay_core::Incoming` lives in the route file.

## Core model (`packages/core`, already written, read `src/lib.rs`)

- **Channel** = one `Provider` (`doku`, `midtrans`) in one `Mode` (`sandbox`,
  `production`). Each channel owns one SQLite file
  `RELAY_DATA_DIR/<provider>-<mode>.sqlite3`, one AES-256-GCM key for
  destination credentials, a `Forward` impl and its public `Endpoint` list.
- **Destination**: name, HTTPS URL on a public domain, optional Bearer token,
  up to 32 custom headers. Secrets are sealed; edits create a new revision.
- **Event**: a verified notification. `(profile, identity)` is unique, so
  repeats are recorded once. Columns shown in the UI: `profile`,
  `external_id`, `reference`, `payment_status`, `amount`, `customer`,
  `received_at`. `body`, `amount`, `customer` are erased after retention.
- **Delivery**: one event to one destination. States `queued`, `sending`,
  `succeeded`, `failed`, `canceled`. Retries after 30 s, 2 min, 10 min on
  network errors, 408, 425, 429, 5xx. Manual retry for `failed`.
- Every forwarded request is `POST` with the original bytes and
  `Content-Type: application/json`, the destination credentials,
  `X-Relay-Provider`, `X-Relay-Environment`, `X-Relay-Event-Id`,
  `X-Relay-Delivery-Id`, `X-Relay-Timestamp`, then the provider's
  `Forward::headers`.

Public API you may call (do not change signatures without telling the root agent):

```rust
relay_core::{Provider, Mode, Incoming, Forward, Endpoint, Channel, Settings, Relay,
             Store, Destination, DestinationInput, HeaderInput, Event, EventDetail,
             EventQuery, Delivery, Job, SaveError, PAGE_SIZE, DELIVERY_STATES}

Channel::open(provider, mode, path, encryption_key, forward).await -> Result<Channel>
Channel::with_endpoints([(label, path)]) -> Channel
Channel::{provider, mode, store, endpoints, name}
Channel::accept(&Incoming, body).await -> Result<bool>      // false = duplicate
Channel::save_destination(Option<id>, DestinationInput).await -> Result<Destination, SaveError>
Store::destinations().await -> Result<Vec<Destination>>
Store::events(&EventQuery).await -> Result<Vec<Event>>      // up to PAGE_SIZE + 1 rows
Store::event(id).await -> Result<Option<EventDetail>>
Store::profiles().await -> Result<Vec<String>>
Store::retry(delivery_id).await -> Result<bool>
Store::delete_event(id).await -> Result<bool>               // false while queued/sending
Store::delete_events().await -> Result<u64>
Relay::new(Settings, channels), settings(), channels(), channel(provider, mode),
Relay::is_admin(token), public_url(path), spawn_workers()
```

## HTTP surface

| Route | Auth | Owner |
| --- | --- | --- |
| `GET /health` → 204 | none | `lib.rs` |
| `POST /webhooks/doku/{mode}/v1.0/access-token/b2b` | DOKU RSA signature | `routes/doku.rs` |
| `POST /webhooks/doku/{mode}/v1/transfer-va/payment`, `/v1.1/transfer-va/payment` | SNAP HMAC (+ B2B JWT) | `routes/doku.rs` |
| `POST /webhooks/doku/{mode}/v1.0/debit/notify`, `/v1.0/qr/qr-mpm-notify` | SNAP HMAC | `routes/doku.rs` |
| `POST /webhooks/midtrans` (alias `POST /api/v1/webhooks/midtrans`, the legacy URL) | SHA-512 `signature_key` | `routes/midtrans.rs` |
| `/api/channels`, `/api/{provider}/{mode}/{destinations,events,deliveries}` | `Authorization: Bearer RELAY_ADMIN_TOKEN` | `routes/api.rs` |
| `/`, `/sign-in`, `/c/{provider}/{mode}/...`, `/static/*` | session cookie | `apps/web` |

### Midtrans rules (port of the Go service, with its bugs fixed)

- Signature: `hex(sha512(order_id + status_code + gross_amount + server_key))`
  compared in constant time. The production key is tried first, then the
  sandbox key. The key that matches selects the channel, so one URL serves
  both modes.
- The Go service appended `-sandbox` to `order_id` and forwarded a re-encoded
  subset of fields. Relay forwards the **original bytes** to the destinations
  of the matching mode and marks the mode in `X-Relay-Environment`.
- Mapping to `Incoming`: `profile = "payment"`, `reference = order_id`,
  `external_id = transaction_id`, `status = transaction_status`,
  `amount = gross_amount`, `customer = customer_details.full_name` (falls back
  to email), `identity = sha256(order_id | transaction_id | transaction_status
  | status_code | fraud_status)`.
- Response: `200 {"message":"ok"}`; bad JSON `400 {"message":"invalid payload"}`;
  bad signature `401 {"message":"invalid signature"}` (same bodies as Go).
- Forward headers: `X-Forwarded-By: midtrans-forwarder` (legacy name kept),
  `Accept: application/json`, `X-Midtrans-Order-Id`, `X-Midtrans-Transaction-Status`.
- Legacy env-driven targets (`*_WEBHOOK_URL` + `*_WEBHOOK_TOKEN`, n8n
  `api_key`) become destinations managed in the dashboard: Bearer token, or a
  custom header named `api_key`.
- Dropped on purpose: the boilerplate `/users` CRUD and JWT login (unauthenticated,
  hardcoded secret, unused by the UI), Swagger, Postgres.

### DOKU rules

Behaviour is unchanged from `doku-forward-payment-axum`. Forward headers:
`X-TIMESTAMP`, `X-PARTNER-ID`, `X-CLIENT-KEY`, `X-EXTERNAL-ID`, `X-SIGNATURE`
(re-signed for the destination path with the mode's secret),
`X-DOKU-External-Id`, `X-DOKU-Profile`.

## Environment

```
RELAY_ADMIN_TOKEN            >= 32 visible ASCII chars
RELAY_BIND                   default 127.0.0.1:3000
RELAY_PUBLIC_URL             origin; HTTPS required when any production channel exists
RELAY_DATA_DIR               default data
RELAY_CALLBACK_MAX_AGE_SECONDS, RELAY_TIMEOUT_SECONDS, RELAY_WORKERS_PER_CHANNEL, RELAY_RETENTION_DAYS

DOKU_{SANDBOX,PRODUCTION}_CLIENT_ID / _SECRET_KEY / _ENCRYPTION_KEY
DOKU_{SANDBOX,PRODUCTION}_B2B_DOKU_PUBLIC_KEY_FILE / _B2B_MERCHANT_PRIVATE_KEY_FILE /
                          _B2B_MERCHANT_PUBLIC_KEY_FILE / _B2B_CLIENT_KEY

MIDTRANS_{SANDBOX,PRODUCTION}_SERVER_KEY / _ENCRYPTION_KEY
```

A channel exists when its required variables are all set; a partial set is a
startup error. Encryption keys are 64 hex chars and must differ per channel.

## Dashboard (`apps/web`)

Server-rendered Askama templates, HTMX for partial updates, Basecoat UI
(`basecoat-css@1.4.5`, vendored under `static/vendor`) for every control:
sidebar, select, combobox, search input, table, badge, dialog, dropdown menu,
tabs, toast, pagination, alert, card, form fields. Copy is Indonesian; code
is English. No inline scripts or CDN requests.

Pages: sign-in (admin token → signed, HttpOnly, SameSite=Strict cookie),
Aktivitas (events table with search, delivery-status select, profile
combobox, detail dialog, retry, delete), Website tujuan (destination table +
create/edit dialog), Integrasi (webhook URLs with copy buttons). A channel
switcher (provider + mode) is always visible.

## Conventions

- Every source file opens with the five-line header
  (`Purpose`, `Caller`, `Dependencies`, `Main functions`, `Side effects`).
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace` must pass.
- Tests use temporary SQLite files (`tempfile`). Never touch a real database.
- Branches `RLY-NNN/<type>-<desc>` from `develop`; Conventional Commits.
