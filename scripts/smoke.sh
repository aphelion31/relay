#!/usr/bin/env bash
# Purpose: Smoke-test both sandbox webhook providers against an isolated relay.
# Caller: Developers running scripts/smoke.sh [path-to-relay-binary].
# Dependencies: bash, curl, openssl, python3 and a built relay binary.
# Main functions: HTTP assertions for channels, notifications and dashboard authentication.
# Side effects: Starts a local relay and leaves isolated PostgreSQL schemas intact.
set -euo pipefail
binary=${1:-target/debug/relay}
[[ -x "$binary" ]] || { echo 'FAIL: relay binary missing or not executable' >&2; exit 1; }
binary=$(cd "$(dirname "$binary")" && pwd -P)/$(basename "$binary")
tmp=$(mktemp -d)
pid=''
cleanup() {
  if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true; fi
  rm -rf -- "$tmp"
}
trap cleanup EXIT
trap 'exit 1' INT TERM
fail() { echo "FAIL: $1" >&2; exit 1; }
pass() { echo "PASS: $1"; }
port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1]); s.close()')
export RELAY_ADMIN_TOKEN=$(openssl rand -hex 32)
export RELAY_BIND="127.0.0.1:$port" RELAY_PUBLIC_URL="http://127.0.0.1:$port"
export DATABASE_URL="${RELAY_TEST_DATABASE_URL:?Set RELAY_TEST_DATABASE_URL}"
export RELAY_DB_SCHEMA_PREFIX="t_$(openssl rand -hex 8)_"
export MIDTRANS_SANDBOX_SERVER_KEY=$(openssl rand -hex 32)
export MIDTRANS_SANDBOX_ENCRYPTION_KEY=$(openssl rand -hex 32)
export DOKU_SANDBOX_CLIENT_ID=$(openssl rand -hex 32)
export DOKU_SANDBOX_SECRET_KEY=$(openssl rand -hex 32)
export DOKU_SANDBOX_ENCRYPTION_KEY=$(openssl rand -hex 32)
# Ignore inherited production settings and never print server logs or credentials.
cd "$tmp"
env -i PATH="$PATH" HOME="${HOME:-/}" RELAY_ADMIN_TOKEN="$RELAY_ADMIN_TOKEN" RELAY_BIND="$RELAY_BIND" RELAY_PUBLIC_URL="$RELAY_PUBLIC_URL" DATABASE_URL="$DATABASE_URL" RELAY_DB_SCHEMA_PREFIX="$RELAY_DB_SCHEMA_PREFIX" MIDTRANS_SANDBOX_SERVER_KEY="$MIDTRANS_SANDBOX_SERVER_KEY" MIDTRANS_SANDBOX_ENCRYPTION_KEY="$MIDTRANS_SANDBOX_ENCRYPTION_KEY" DOKU_SANDBOX_CLIENT_ID="$DOKU_SANDBOX_CLIENT_ID" DOKU_SANDBOX_SECRET_KEY="$DOKU_SANDBOX_SECRET_KEY" DOKU_SANDBOX_ENCRYPTION_KEY="$DOKU_SANDBOX_ENCRYPTION_KEY" "$binary" >"$tmp/server.log" 2>&1 &
pid=$!
base="http://127.0.0.1:$port"
for _ in {1..100}; do
  status=$(curl -s -o /dev/null -w '%{http_code}' --max-time 1 "$base/health" || true)
  [[ "$status" == 204 ]] && break
  kill -0 "$pid" 2>/dev/null || fail 'server exited before health check'
  sleep 0.1
done
[[ "$status" == 204 ]] || fail 'health check timed out'
pass 'health'
call() { curl -sS --max-time 10 -o "$tmp/response" -w '%{http_code}' "$@"; }
json_check() { python3 -c 'import json,sys; v=json.load(open(sys.argv[1])); assert eval(sys.argv[2], {"__builtins__": {}}, {"v":v, "any":any, "len":len})' "$tmp/response" "$1"; }
status=$(call -H "Authorization: Bearer $RELAY_ADMIN_TOKEN" "$base/api/channels")
[[ "$status" == 200 ]] && json_check 'any(x["provider"] == "doku" and x["mode"] == "sandbox" for x in v) and any(x["provider"] == "midtrans" and x["mode"] == "sandbox" for x in v)' || fail 'sandbox channels'
pass 'sandbox channels'
status=$(call -X POST -H "Authorization: Bearer $RELAY_ADMIN_TOKEN" -H 'Content-Type: application/json' --data '{"name":"Smoke","url":"https://example.com/hook","active":true,"bearerToken":"smoke-token"}' "$base/api/midtrans/sandbox/destinations")
[[ "$status" == 201 ]] || fail 'create destination'
pass 'create destination'
signature=$(printf '%s' "smoke-order200100.00$MIDTRANS_SANDBOX_SERVER_KEY" | openssl dgst -sha512 | awk '{print $NF}')
body=$(printf '{"order_id":"smoke-order","status_code":"200","gross_amount":"100.00","transaction_id":"smoke-tx","transaction_status":"settlement","signature_key":"%s"}' "$signature")
status=$(call -H 'Content-Type: application/json' --data "$body" "$base/webhooks/midtrans")
[[ "$status" == 200 ]] && json_check 'v["message"] == "ok"' || fail 'Midtrans valid signature'
pass 'Midtrans valid signature'
status=$(call -H 'Content-Type: application/json' --data '{"order_id":"smoke-order","status_code":"200","gross_amount":"100.00","signature_key":"bad"}' "$base/webhooks/midtrans")
[[ "$status" == 401 ]] || fail 'Midtrans invalid signature'
pass 'Midtrans invalid signature'
status=$(call -H 'Content-Type: application/json' --data "$body" "$base/api/v1/webhooks/midtrans")
[[ "$status" == 200 ]] && json_check 'v["message"] == "ok"' || fail 'Midtrans legacy alias'
pass 'Midtrans legacy alias'
status=$(call -H "Authorization: Bearer $RELAY_ADMIN_TOKEN" "$base/api/midtrans/sandbox/events")
[[ "$status" == 200 ]] && json_check 'len(v) == 1 and v[0]["reference"] == "smoke-order" and len(v[0]["deliveries"]) == 1' || fail 'Midtrans event and delivery'
pass 'Midtrans event and delivery'
path='/webhooks/doku/sandbox/v1.0/debit/notify'
doku_body='{"originalPartnerReferenceNo":"smoke-doku","originalReferenceNo":"doku-1","originalExternalId":"1234","latestTransactionStatus":"00","transactionStatusDesc":"Success","amount":{"value":"10000.00","currency":"IDR"}}'
timestamp=$(date -u '+%Y-%m-%dT%H:%M:%SZ')
digest=$(printf '%s' "$doku_body" | openssl dgst -sha256 | awk '{print $NF}')
export SMOKE_DOKU_MESSAGE="POST:$path::$digest:$timestamp"
doku_signature=$(python3 -c 'import os,hmac,hashlib,base64; print(base64.b64encode(hmac.new(os.environ["DOKU_SANDBOX_SECRET_KEY"].encode(),os.environ["SMOKE_DOKU_MESSAGE"].encode(),hashlib.sha512).digest()).decode())')
status=$(call -H 'Content-Type: application/json' -H "x-partner-id: $DOKU_SANDBOX_CLIENT_ID" -H 'x-external-id: smoke-123' -H "x-timestamp: $timestamp" -H "x-signature: $doku_signature" --data "$doku_body" "$base$path")
[[ "$status" == 200 ]] || fail 'DOKU direct debit notification'
pass 'DOKU direct debit notification'
status=$(call -H "Authorization: Bearer $RELAY_ADMIN_TOKEN" "$base/api/doku/sandbox/events")
[[ "$status" == 200 ]] && json_check 'len(v) == 1 and v[0]["reference"] == "smoke-doku" and v[0]["profile"] == "debit"' || fail 'DOKU event'
pass 'DOKU event'
# Check CSP on every dashboard response, including rejected mutations and assets.
dashboard() {
  local code
  code=$(curl -sS --max-time 10 -o "$tmp/response" -D "$tmp/headers" -w '%{http_code}' "$@") || fail 'dashboard request failed'
  grep -qi '^content-security-policy:' "$tmp/headers" || fail "dashboard CSP missing (HTTP $code)"
  printf '%s' "$code"
}
status=$(dashboard "$base/")
[[ "$status" == 303 ]] && grep -qi '^location: /sign-in' "$tmp/headers" || fail "GET / unauthenticated redirect (HTTP $status)"
pass 'dashboard unauthenticated redirect and CSP'
status=$(dashboard "$base/sign-in")
[[ "$status" == 200 ]] && grep -qi '^content-type: text/html' "$tmp/headers" || fail "GET /sign-in HTML (HTTP $status)"
pass 'sign-in page and CSP'
status=$(dashboard -H 'Sec-Fetch-Site: same-origin' --data 'token=wrong' "$base/sign-in")
[[ "$status" == 401 ]] || fail "POST /sign-in wrong token (HTTP $status)"
pass 'wrong token rejected and CSP'
status=$(dashboard -H 'Sec-Fetch-Site: same-origin' --data-urlencode "token=$RELAY_ADMIN_TOKEN" -c "$tmp/cookies" "$base/sign-in")
[[ "$status" == 303 ]] && grep -Eqi '^set-cookie: relay_session=[^;]+;.*httponly' "$tmp/headers" && grep -q 'relay_session' "$tmp/cookies" || fail "POST /sign-in session cookie (HTTP $status)"
pass 'sign-in cookie and CSP'
status=$(dashboard -b "$tmp/cookies" "$base/")
[[ "$status" == 303 ]] && grep -Eqi '^location: /c/[^/]+/[^/]+/activity' "$tmp/headers" || fail "GET / authenticated redirect (HTTP $status)"
pass 'authenticated redirect and CSP'
status=$(dashboard -b "$tmp/cookies" "$base/c/midtrans/sandbox/activity")
[[ "$status" == 200 ]] && grep -q 'smoke-order' "$tmp/response" || fail "GET Midtrans activity (HTTP $status)"
pass 'Midtrans activity and CSP'
status=$(dashboard -b "$tmp/cookies" "$base/c/midtrans/sandbox/destinations")
[[ "$status" == 200 ]] && grep -q 'Smoke' "$tmp/response" && ! grep -q 'smoke-token' "$tmp/response" || fail "GET Midtrans destinations (HTTP $status)"
pass 'destinations and secret redaction and CSP'
status=$(dashboard -b "$tmp/cookies" "$base/c/doku/sandbox/integration")
[[ "$status" == 200 ]] && grep -q '/webhooks/doku/sandbox/v1.0/debit/notify' "$tmp/response" || fail "GET DOKU integration (HTTP $status)"
pass 'DOKU integration and CSP'
status=$(dashboard --data 'token=wrong' "$base/sign-in")
[[ "$status" == 403 ]] || fail "POST /sign-in without same-origin proof (HTTP $status)"
pass 'CSRF rejection and CSP'
status=$(dashboard "$base/static/app.css")
[[ "$status" == 200 ]] && grep -qi '^content-type: text/css' "$tmp/headers" || fail "GET /static/app.css (HTTP $status)"
pass 'CSS asset and CSP'
