#!/usr/bin/env bash
# oidc-device-e2e.sh: log the real `chorus` TUI in to a real chorusd both ways a device can,
# against a real IdP (Dex in podman), with the browser's part scripted in curl:
#   A. the IdP device flow: `chorus login --method idp` runs RFC 8628 at Dex as the public client
#      chorus-tui; the person enters the code at Dex; chorusd verifies the ID token and issues a key;
#   B. native pairing: `chorus login --method pair`; a person signed in to chorus (OIDC session)
#      approves the code at /api/auth/device/approve; the TUI's poll receives a key.
# Both keys must work as bearers on /api/me, and the credentials file must be mode 0600.
#
#   bash docs/scripts/oidc-device-e2e.sh      # needs podman, network for the first image pull
#
# Not part of gate.sh (podman + an image). Everything is local: Dex on 127.0.0.1:5557, chorusd on
# 127.0.0.1:47535, data and the TUI's config dir in a temp dir.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
WORK="$(mktemp -d)"
DEX_IMAGE="${DEX_IMAGE:-ghcr.io/dexidp/dex:v2.44.0}"
CHORUS="http://127.0.0.1:47535"
DEX="http://127.0.0.1:5557/dex"
cleanup() {
  podman rm -f chorus-device-e2e-dex >/dev/null 2>&1 || true
  [[ -n "${CPID:-}" ]] && kill "$CPID" 2>/dev/null || true
  [[ -n "${TPID:-}" ]] && kill "$TPID" 2>/dev/null || true
  rm -rf "$WORK"
}
trap cleanup EXIT
say() { printf '== oidc-device-e2e: %s\n' "$*"; }
fail() { say "FAIL: $*"; exit 1; }

say "writing a Dex config (user owner / password; clients chorus and public chorus-tui)"
# The bcrypt hash of "password" is the one oidc-e2e.sh checked with bcrypt.checkpw.
cat > "$WORK/dex.yaml" <<YAML
issuer: $DEX
storage: { type: memory }
web: { http: 127.0.0.1:5557 }
oauth2: { skipApprovalScreen: true }
enablePasswordDB: true
staticClients:
  - id: chorus
    name: chorus
    secret: e2e-client-secret
    redirectURIs: ['$CHORUS/auth/oidc/callback']
  - id: chorus-tui
    name: chorus TUI
    public: true
    # Dex sends its device flow through /auth with the literal, relative redirect_uri
    # /device/callback and refuses it unless registered so (found by this test).
    redirectURIs: ['/device/callback']
staticPasswords:
  - email: owner@example.test
    hash: "\$2b\$10\$jENjY5EO7z4Y9cQApsHrWOZY4SypJqaxN/JN2E5igHz61UushxKOG"
    username: owner
    userID: 08a8684b-db88-4b73-90a9-3cd1661f5466
YAML
printf 'e2e-client-secret\n' > "$WORK/client-secret"
mkdir -p "$WORK/lib" "$WORK/config"

say "starting Dex ($DEX_IMAGE)"
podman run -d --rm --name chorus-device-e2e-dex --network host -v "$WORK/dex.yaml:/etc/dex/config.yaml:ro,Z" \
  "$DEX_IMAGE" dex serve /etc/dex/config.yaml >/dev/null
for _ in $(seq 50); do curl -sf "$DEX/.well-known/openid-configuration" >/dev/null && break; sleep 0.2; done
DISCO=$(curl -sf "$DEX/.well-known/openid-configuration") || { podman logs chorus-device-e2e-dex; fail "Dex did not come up"; }
[[ "$DISCO" == *device_authorization_endpoint* ]] || fail "Dex advertises no device_authorization_endpoint"

say "building chorusd and chorus (debug) and starting chorusd with OIDC"
cargo build -q -p chorus-server -p chorus-tui --manifest-path "$ROOT/Cargo.toml"
BIN="$ROOT/target/debug"
# No `user add`: the first OIDC login creates `owner` (linking an existing account needs
# --oidc-link-existing and a preferred_username, which Dex v2.44 static users lack).
NO_COLOR=1 "$BIN/chorusd" --db "$WORK/chorus.db" serve --root "$WORK/lib" --listen 127.0.0.1:47535 \
  --auth-mode oidc --oidc-issuer "$DEX" --oidc-client-id chorus --oidc-client-secret-file "$WORK/client-secret" \
  --oidc-device-client-id chorus-tui --public-url "$CHORUS" --insecure-cookies > "$WORK/chorusd.log" 2>&1 &
CPID=$!
for _ in $(seq 100); do curl -s -o /dev/null "$CHORUS/api/auth/device/methods" && break; sleep 0.2; done
METHODS=$(curl -s "$CHORUS/api/auth/methods") || { tail -5 "$WORK/chorusd.log"; fail "chorusd did not come up"; }
echo "   $METHODS"
[[ "$METHODS" == *'"client_id":"chorus-tui"'* ]] || { tail -5 "$WORK/chorusd.log"; fail "methods don't offer the IdP device flow"; }

# Start `chorus login` in the background; wait until it prints the user code.
tui_login() {
  XDG_CONFIG_HOME="$WORK/config" "$BIN/chorus" login "$CHORUS" --method "$1" --name "$2" > "$WORK/tui-$1.out" 2>&1 &
  TPID=$!
  for _ in $(seq 100); do grep -q 'enter the code' "$WORK/tui-$1.out" && break; sleep 0.1; done
  CODE=$(grep -o 'enter the code *[A-Z0-9-]*' "$WORK/tui-$1.out" | awk '{print $NF}')
  [[ -n "$CODE" ]] || { cat "$WORK/tui-$1.out"; fail "the TUI showed no code"; }
  say "   the TUI shows code $CODE"
}
tui_done() {
  for _ in $(seq 150); do kill -0 "$TPID" 2>/dev/null || break; sleep 0.2; done
  wait "$TPID" || { cat "$WORK/tui-$1.out"; tail -5 "$WORK/chorusd.log"; fail "chorus login --method $1 failed"; }
  TPID=""
  grep -q 'Logged in as owner' "$WORK/tui-$1.out" || { cat "$WORK/tui-$1.out"; fail "no success line"; }
}
# Log in at Dex's password form starting from URL $1; print where Dex finally redirects.
dex_login() {
  local jar="$2" form next
  form=$(curl -s -L -o "$WORK/form.body" -w '%{url_effective}' -b "$jar" -c "$jar" "$1")
  [[ -n "${E2E_DEBUG:-}" ]] && { say "form at $form" >&2; cp "$WORK/form.body" "$E2E_DEBUG/form-$(date +%s%N).html"; grep -o -i -E "invalid[^<]*|error[^<]*|action=\"[^\"]*\"" "$WORK/form.body" | head -5 >&2; }
  next=$(curl -s -o "$WORK/login.body" -w '%{redirect_url}' -b "$jar" -c "$jar" \
    --data-urlencode login=owner@example.test --data-urlencode password=password "$form")
  while [[ "$next" == "$DEX"* && "$next" != "$DEX/device/callback"* ]]; do
    next=$(curl -s -o /dev/null -w '%{redirect_url}' -b "$jar" -c "$jar" "$next")
  done
  printf '%s' "$next"
}

say "A1. chorus login --method idp: device code from Dex"
tui_login idp "TUI via Dex"
say "A2. the person enters the code at Dex and logs in"
DJAR="$WORK/dex-jar"
VERIFY=$(curl -s -o /dev/null -w '%{redirect_url}' -b "$DJAR" -c "$DJAR" --data-urlencode "user_code=$CODE" "$DEX/device/auth/verify_code")
[[ -n "$VERIFY" ]] || fail "Dex did not accept the user code"
CB=$(dex_login "$VERIFY" "$DJAR")
[[ "$CB" == "$DEX/device/callback"* ]] || { grep -o -i -E "invalid[^<]*|error[^<]*" "$WORK/login.body" | head -3; fail "no device callback: $CB"; }
DONE=$(curl -s -L -b "$DJAR" -c "$DJAR" "$CB")
[[ "$DONE" == *"uccess"* || "$DONE" == *"ompleted"* || "$DONE" == *"return to"* ]] || say "   (Dex's final page did not say success; the poll decides)"
say "A3. the TUI's poll gets the ID token; chorusd exchanges it for a device key"
tui_done idp
CRED="$WORK/config/chorus/credentials.json"
key_of() { python3 -c 'import json,sys; print(next(iter(json.load(open(sys.argv[1])).values()))["api_key"])' "$CRED"; }
ME=$(curl -s -H "authorization: Bearer $(key_of)" "$CHORUS/api/me")
echo "   $ME"
[[ "$ME" == *'"device":"TUI via Dex"'* ]] || fail "the IdP-flow key does not work"

say "B1. a browser session for owner (OIDC login, as in oidc-e2e.sh)"
JAR="$WORK/jar"
AUTH_URL=$(curl -s -o /dev/null -w '%{redirect_url}' -c "$JAR" "$CHORUS/auth/oidc/login")
CALLBACK=$(dex_login "$AUTH_URL" "$JAR")
[[ "$CALLBACK" == "$CHORUS/auth/oidc/callback?"* ]] || fail "no callback to chorus: $CALLBACK"
curl -s -o /dev/null -b "$JAR" -c "$JAR" "$CALLBACK"
[[ "$(curl -s -b "$JAR" "$CHORUS/api/me")" == *'"via":"session"'* ]] || fail "no session"
say "B2. chorus login --method pair"
tui_login pair "TUI paired"
say "B3. the signed-in person looks the code up, then approves it"
PENDING=$(curl -s -b "$JAR" -H 'content-type: application/json' -d "{\"user_code\":\"$CODE\"}" "$CHORUS/api/auth/device/pending")
echo "   $PENDING"
[[ "$PENDING" == *'"device_name":"TUI paired"'* && "$PENDING" == *'"requested_from":"127.0.0.1"'* ]] || fail "bad pending: $PENDING"
APPROVED=$(curl -s -o /dev/null -w '%{http_code}' -b "$JAR" -H 'content-type: application/json' \
  -d "{\"user_code\":\"$CODE\"}" "$CHORUS/api/auth/device/approve")
[[ "$APPROVED" == 200 ]] || fail "approve answered $APPROVED"
tui_done pair

say "C. the pairing key (stored over the first: same server) works; the credentials file is private"
[[ "$(stat -c %a "$CRED")" == 600 ]] || fail "credentials mode $(stat -c %a "$CRED")"
ME=$(curl -s -H "authorization: Bearer $(key_of)" "$CHORUS/api/me")
echo "   $ME"
[[ "$ME" == *'"via":"device"'* && "$ME" == *'"device":"TUI paired"'* ]] || fail "the stored key does not work"
DEVICES=$("$BIN/chorusd" --db "$WORK/chorus.db" device list 2>/dev/null)
echo "$DEVICES" | sed 's/^/   /'
[[ "$DEVICES" == *"TUI via Dex"* && "$DEVICES" == *"TUI paired"* ]] || fail "devices missing"
! grep -q -e chk_ -e chd_ -e e2e-client-secret "$WORK/chorusd.log" || fail "a key or code reached the log"

say "PASS"
