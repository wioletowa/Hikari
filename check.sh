#!/bin/sh
# Полная проверка: тесты, сборка без модулей, отладочная сборка со всеми. Процессор пользователя
# больше 10 потоков не тянет, поэтому ограничены и сборка, и тесты, а два запуска встают в очередь.
#   ./check.sh             всё
#   ./check.sh ИМЯ …       только тесты с этими именами
# Снимки экранов из тестов — target/check/shots, полный журнал — target/check/tests.log
cd "$(dirname "$0")" || exit 1
D="$PWD/target/check"
mkdir -p "$D/shots"
exec 9>"$D/lock"
flock 9
export CARGO_BUILD_JOBS=10 RUST_TEST_THREADS=10
L="taskset -c 0-9 nice -n 15"
HIKARI_TEST_SHOTS="$D/shots" HIKARI_TEST_ICONS=Adwaita $L cargo test --features full -- "$@" >"$D/tests.log" 2>&1
rc=$?
grep -E '^(error|warning)|^test result|\.\.\. FAILED|panicked at' -A5 "$D/tests.log" | cut -c1-200 | head -60
[ $rc -ne 0 ] && exit $rc
[ $# -gt 0 ] && exit 0
$L cargo check 2>&1 | grep -E '^(error|warning)|Finished' -A6
$L cargo build --features full 2>&1 | grep -E '^(error|warning)|Finished' -A6
