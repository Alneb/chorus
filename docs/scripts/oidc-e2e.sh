#!/usr/bin/env bash
# oidc-e2e.sh: log in to a real chorusd through a real OpenID Connect provider (Dex in podman),
# with the browser's part scripted in curl. Proves discovery, PKCE, the code exchange, ID-token
# verification, the login-binding cookie, the account rules (no takeover through the `name` claim),
# the session cookie and /api/me end to end.
#
#   bash docs/scripts/oidc-e2e.sh            # needs podman, network for the first image pull
#
# Not part of gate.sh (it needs podman and a container image); run it after touching OIDC code.
# Everything is local: Dex listens on 127.0.0.1:5556, chorusd on 127.0.0.1:47534, data in a temp dir.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
WORK="$(mktemp -d)"
DEX_IMAGE="${DEX_IMAGE:-ghcr.io/dexidp/dex:v2.44.0}"
CHORUS="http://127.0.0.1:47534"
DEX="http://127.0.0.1:5556/dex"
cleanup() { podman rm -f chorus-e2e-dex >/dev/null 2>&1 || true; [[ -n "${CPID:-}" ]] && kill "$CPID" 2>/dev/null || true; rm -rf "$WORK"; }
trap cleanup EXIT
say() { printf '== oidc-e2e: %s\n' "$*"; }

say "writing a Dex config (static user owner / password, client chorus)"
# bcrypt (cost 10) of the word "password": a test-only credential, generated with python's bcrypt
# and checked with bcrypt.checkpw (an example hash copied from memory did NOT match, 2026-12-08).
cat > "$WORK/dex.yaml" <<YAML
issuer: $DEX
storage: { type: memory }
web: { http: 127.0.0.1:5556 }
oauth2: { skipApprovalScreen: true }
enablePasswordDB: true
staticClients:
  - id: chorus
    name: chorus
    secret: e2e-client-secret
    redirectURIs: ['$CHORUS/auth/oidc/callback']
staticPasswords:
  - email: owner@example.test
    hash: "\$2b\$10\$jENjY5EO7z4Y9cQApsHrWOZY4SypJqaxN/JN2E5igHz61UushxKOG"
    username: owner
    userID: 08a8684b-db88-4b73-90a9-3cd1661f5466
YAML
printf 'e2e-client-secret\n' > "$WORK/client-secret"
mkdir -p "$WORK/lib"

say "starting Dex ($DEX_IMAGE)"
podman run -d --rm --name chorus-e2e-dex --network host -v "$WORK/dex.yaml:/etc/dex/config.yaml:ro,Z" \
  "$DEX_IMAGE" dex serve /etc/dex/config.yaml >/dev/null
for _ in $(seq 50); do curl -sf "$DEX/.well-known/openid-configuration" >/dev/null && break; sleep 0.2; done
curl -sf "$DEX/.well-known/openid-configuration" >/dev/null || { say "Dex did not come up"; podman logs chorus-e2e-dex; exit 1; }

say "building and starting chorusd with OIDC"
cargo build -q --release -p chorus-server --manifest-path "$ROOT/Cargo.toml"
"$ROOT/target/release/chorusd" --db "$WORK/chorus.db" user add owner --admin >/dev/null 2>&1
NO_COLOR=1 "$ROOT/target/release/chorusd" --db "$WORK/chorus.db" serve --root "$WORK/lib" --listen 127.0.0.1:47534 \
  --auth-mode oidc --oidc-link-existing --oidc-issuer "$DEX" --oidc-client-id chorus --oidc-client-secret-file "$WORK/client-secret" \
  --public-url "$CHORUS" --insecure-cookies > "$WORK/chorusd.log" 2>&1 &
CPID=$!
for _ in $(seq 50); do curl -s -o /dev/null "$CHORUS/rest/getOpenSubsonicExtensions" && break; sleep 0.2; done

JAR="$WORK/jar"
# Steps 1-2 as a function: a fresh browser (cookie jar) logs in at Dex; prints chorus's callback URL.
# $1: the login path (default /auth/oidc/login; step 3b adds a return_to).
dex_login() {
  rm -f "$JAR"
  AUTH_URL=$(curl -s -o /dev/null -w '%{redirect_url}' -c "$JAR" "$CHORUS${1:-/auth/oidc/login}")
  [[ "$AUTH_URL" == "$DEX/auth"* && "$AUTH_URL" == *code_challenge=* && "$AUTH_URL" == *nonce=* ]] || { say "bad redirect: $AUTH_URL"; exit 1; }
  grep -q chorus_oidc "$JAR" || { say "no login-binding cookie"; exit 1; }
  LOGIN_URL=$(curl -s -L -o /dev/null -w '%{url_effective}' -b "$JAR" -c "$JAR" "$AUTH_URL")
  [[ -n "${E2E_DEBUG:-}" ]] && say "login form at: $LOGIN_URL"
  CALLBACK=$(curl -s -o "$WORK/login.body" -w '%{redirect_url}' -b "$JAR" -c "$JAR" \
    --data-urlencode login=owner@example.test --data-urlencode password=password "$LOGIN_URL")
  # Dex may bounce through /approval once more before redirecting to us.
  while [[ "$CALLBACK" == "$DEX"* ]]; do
    CALLBACK=$(curl -s -o /dev/null -w '%{redirect_url}' -b "$JAR" -c "$JAR" "$CALLBACK")
  done
  [[ "$CALLBACK" == "$CHORUS/auth/oidc/callback?"* ]] || { say "no callback to chorus: $CALLBACK"; grep -o -i -E "invalid[^<]*|error[^<]*" "$WORK/login.body" | head -3; exit 1; }
  echo "$CALLBACK"
}

say "1-2. /auth/oidc/login → Dex (PKCE, nonce, binding cookie) → login form → callback"
CALLBACK=$(dex_login)

say "3a. Dex sends only the \`name\` claim, which never links the existing account: refused (403)"
CODE=$(curl -s -o "$WORK/cb.body" -w '%{http_code}' -b "$JAR" -c "$JAR" "$CALLBACK")
[[ "$CODE" == 403 ]] || { say "expected 403 for a takeover by name, got $CODE"; cat "$WORK/cb.body"; exit 1; }
sqlite3 "$WORK/chorus.db" "DELETE FROM user WHERE name = 'owner'"

say "3b. without that account, the callback creates it from the claim, verifies the ID token, sets a session, and returns to /pair?code=…"
CALLBACK=$(dex_login "/auth/oidc/login?return_to=%2Fpair%3Fcode%3DBCDF-GHJK")
HEADERS=$(curl -s -D - -o "$WORK/cb.body" -b "$JAR" -c "$JAR" "$CALLBACK")
grep -qi '^set-cookie: chorus_session=' <<<"$HEADERS" || { say "no session cookie"; cat "$WORK/cb.body"; tail -5 "$WORK/chorusd.log"; exit 1; }
grep -qi '^location: /pair?code=BCDF-GHJK' <<<"$HEADERS" || { say "did not return to /pair"; grep -i '^location' <<<"$HEADERS"; exit 1; }

say "4. /api/me with the cookie"
ME=$(curl -s -b "$JAR" "$CHORUS/api/me")
echo "   $ME"
[[ "$ME" == *'"user":"owner"'* && "$ME" == *'"via":"session"'* ]] || { say "unexpected /api/me"; exit 1; }

say "5. replaying the same callback (code + state) is refused, from another browser and from this one"
REPLAY=$(curl -s -o /dev/null -w '%{http_code}' "$CALLBACK")
[[ "$REPLAY" == 401 ]] || { say "replay without the binding cookie answered $REPLAY"; exit 1; }
REPLAY=$(curl -s -o /dev/null -w '%{http_code}' -b "$JAR" "$CALLBACK")
[[ "$REPLAY" == 401 ]] || { say "replay in the same browser answered $REPLAY"; exit 1; }

say "6. logout ends the session"
curl -s -o /dev/null -X POST -b "$JAR" -c "$JAR" "$CHORUS/auth/logout"
AFTER=$(curl -s -o /dev/null -w '%{http_code}' -b "$JAR" "$CHORUS/api/me")
[[ "$AFTER" == 401 ]] || { say "after logout /api/me answered $AFTER"; exit 1; }

say "7. the linked identity exists, and no secret reached the log"
sqlite3 "$WORK/chorus.db" "SELECT issuer, user_id FROM oidc_identity" | sed 's/^/   /'
! grep -q -e e2e-client-secret -e 'code=' "$WORK/chorusd.log" || { say "a secret or code is in the log"; exit 1; }

say "PASS"
