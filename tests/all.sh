#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
export BINARY="${BINARY:-target/release/takt}"
export BROWSER_TESTS="${BROWSER_TESTS:-true}"
test -x "$BINARY"
TEST_SUITE=market sh tests/run.sh
TEST_SUITE=sync sh tests/run.sh
python3 tests/analytics.py
python3 tests/promos.py
python3 tests/landing.py
python3 tests/platform_growth.py
python3 tests/enterprise.py
python3 tests/discovery.py
python3 tests/categories.py
