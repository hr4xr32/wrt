#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
database="takt_test_$$"
port="${TEST_PORT:-18091}"
export TEST_URL="http://127.0.0.1:$port"
export PUBLIC_URL="$TEST_URL" BIND="127.0.0.1:$port" DEMO_MODE=true DATABASE_URL="postgres:///$database"
export SMS_PER_PEER_10M=12 SMS_DAILY_BUDGET=14
binary="${BINARY:-target/debug/takt}"
test -x "$binary"
createdb "$database"
cleanup() {
    if [ -n "${server:-}" ]; then kill "$server" 2>/dev/null || true; wait "$server" 2>/dev/null || true; fi
    dropdb "$database"
}
trap cleanup EXIT
"$binary" &
server=$!
attempt=0
until curl -sf "$TEST_URL/health" >/dev/null; do
    attempt=$((attempt+1))
    [ "$attempt" -lt 90 ] || exit 1
    sleep 1
done
case "${TEST_SUITE:-market}" in
    market)
        python3 tests/market.py
        if [ "${BROWSER_TESTS:-false}" = true ]; then python3 tests/browser.py; fi
        python3 tests/sms_limits.py
        ;;
    sync) python3 tests/sync.py ;;
    *) echo 'Unknown TEST_SUITE' >&2; exit 2 ;;
esac
