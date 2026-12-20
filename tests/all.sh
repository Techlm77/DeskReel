#!/bin/sh
# Every test: first those that need nothing, then those on hidden desktops (see run.sh in
# tests/container). The desktop tests take about ten minutes; measure.py is run by hand.
set -eu
cd "$(dirname "$0")/.."
cargo build --release --locked
cargo test --release --locked
run=tests/container/run.sh
$run sh /src/tests/kde/run.sh
for test in test_sway test_plasma test_window test_ways test_others; do
    echo "== $test"
    $run python3 "/src/tests/desktop/$test.py"
done
$run python3 /src/tests/desktop/switch.py sway
$run python3 /src/tests/desktop/switch.py plasma
