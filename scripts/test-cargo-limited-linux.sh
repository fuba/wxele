#!/usr/bin/env bash
set -euo pipefail
script_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)
test_root=$(mktemp -d /tmp/wxele-budget-tests.XXXXXXXX)
cleanup() {
    [[ "$test_root" == /tmp/wxele-budget-tests.* && -d "$test_root" && ! -L "$test_root" ]] || return 1
    rm -rf -- "$test_root"
}
trap cleanup EXIT
project="$test_root/project space"
mkdir -p "$project/scripts" "$project/target" "$test_root/bin" "$test_root/other"
cp -- "$script_dir/cargo-limited-linux.sh" "$project/scripts/"
printf 'keep\n' >"$project/source-sentinel"
printf 'other\n' >"$test_root/other/sentinel"
export WXELE_FAKE_TARGET="$project/target"
export WXELE_FAKE_LOG="$test_root/args"
export CARGO_HOME="$test_root/cargo home"
export PATH="$test_root/bin:$PATH"
cat >"$test_root/bin/cargo" <<'FAKE'
#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$@" >>"$WXELE_FAKE_LOG"
if [[ "$1" == clean ]]; then
    rm -f -- "$WXELE_FAKE_TARGET/probe"
    if [[ " $* " != *' --package wxele '* ]]; then
        rm -f -- "$WXELE_FAKE_TARGET/dependency"
    fi
    exit 0
fi
case "${WXELE_FAKE_MODE:-ok}" in
    exit42) exit 42 ;;
    grow)
        truncate -s 2000000 "$WXELE_FAKE_TARGET/probe"
        (sleep 12; printf 'leaked\n' >"$WXELE_FAKE_LATE") &
        wait
        ;;
    fail_local_measurement)
        touch "$WXELE_FAKE_DU_MARKER.armed"
        sleep 4
        printf 'leaked\n' >"$WXELE_FAKE_LATE"
        ;;
    replace)
        # Simulate a linker producing the new artifact before replacing the old.
        truncate -s "${WXELE_FAKE_REPLACEMENT_BYTES:-350000}" "$WXELE_FAKE_TARGET/replacement"
        sleep 2
        ;;
    finish_during_measure)
        truncate -s 2000000 "$WXELE_FAKE_TARGET/probe"
        for _ in {1..200}; do
            [[ -f "$WXELE_FAKE_DU_MARKER" ]] && break
            sleep .05
        done
        [[ -f "$WXELE_FAKE_DU_MARKER" ]]
        rm -- "$WXELE_FAKE_TARGET/probe"
        ;;
    grow_cache)
        printf 'generated\n' >"$WXELE_FAKE_TARGET/probe"
        truncate -s 2000000 "$WXELE_FAKE_CACHE/registry"
        (sleep 12; printf 'leaked\n' >"$WXELE_FAKE_LATE") &
        wait
        ;;
    grow_during_external_scan)
        touch "$WXELE_FAKE_DU_MARKER.armed"
        for _ in {1..150}; do
            [[ -f "$WXELE_FAKE_DU_MARKER.started" ]] && break
            sleep .05
        done
        [[ -f "$WXELE_FAKE_DU_MARKER.started" ]]
        truncate -s 2000000 "$WXELE_FAKE_TARGET/probe"
        sleep 3
        printf 'leaked\n' >"$WXELE_FAKE_LATE"
        sleep 8
        ;;
    create_other_target)
        mkdir -- "$WXELE_CARGO_OTHER_TARGET"
        truncate -s 2000000 "$WXELE_CARGO_OTHER_TARGET/probe"
        sleep 12
        ;;
    create_default_cache)
        mkdir -p -- "$CARGO_HOME/registry"
        truncate -s 2000000 "$CARGO_HOME/registry/probe"
        sleep 12
        ;;
    redirect_default_cache)
        mv -- "$CARGO_HOME/registry" "$CARGO_HOME/registry-original"
        ln -s -- "$WXELE_FAKE_TARGET" "$CARGO_HOME/registry"
        sleep 12
        ;;
esac
FAKE
chmod +x "$test_root/bin/cargo"
export WXELE_FAKE_DU_MARKER="$test_root/du-failed-once"
cat >"$test_root/bin/du" <<'FAKE'
#!/usr/bin/env bash
set -euo pipefail
case "${WXELE_FAKE_DU_MODE:-ok}" in
    once)
        if [[ ! -e "$WXELE_FAKE_DU_MARKER" ]]; then
            touch "$WXELE_FAKE_DU_MARKER"
            printf 'du: simulated disappearing file\n' >&2
            exit 1
        fi
        ;;
    always) exit 1 ;;
    fail_during_build)
        if [[ "${@: -1}" == "$WXELE_FAKE_TARGET" && -f "$WXELE_FAKE_DU_MARKER.armed" ]]; then
            failures=$(cat "$WXELE_FAKE_DU_MARKER.armed")
            printf '%s\n' "$((failures + 1))" >"$WXELE_FAKE_DU_MARKER.armed"
            if (( failures == 2 )); then rm -- "$WXELE_FAKE_DU_MARKER.armed"; fi
            printf 'du: simulated inaccessible target\n' >&2
            exit 1
        fi
        ;;
    slow_external)
        if [[ "${@: -1}" == "$WXELE_CARGO_OTHER_TARGET" && -f "$WXELE_FAKE_DU_MARKER.armed" && ! -f "$WXELE_FAKE_DU_MARKER.started" ]]; then
            touch "$WXELE_FAKE_DU_MARKER.started"
            sleep 6
        fi
        ;;
    finish_during_measure)
        if [[ "${@: -1}" == "$WXELE_FAKE_TARGET" && -f "$WXELE_FAKE_TARGET/probe" ]]; then
            /usr/bin/du "$@"
            touch "$WXELE_FAKE_DU_MARKER"
            for _ in {1..50}; do
                [[ ! -f "$WXELE_FAKE_TARGET/probe" ]] && break
                sleep .05
            done
            sleep .2
            exit 0
        fi
        ;;
esac
exec /usr/bin/du "$@"
FAKE
chmod +x "$test_root/bin/du"
run_case() {
    local expected=$1
    shift
    local status=0
    "$@" >"$test_root/output" 2>&1 || status=$?
    if (( status != expected )); then
        cat "$test_root/output" >&2
        printf 'Expected status %s, got %s.\n' "$expected" "$status" >&2
        exit 1
    fi
}
runner=(bash "$project/scripts/cargo-limited-linux.sh")
export WXELE_CARGO_RESERVED_BYTES=0 WXELE_CARGO_OTHER_TARGET= WXELE_CARGO_CACHE_DIRS= WXELE_FAKE_MODE=ok
export WXELE_CARGO_EXTRA_CACHE_DIRS=
run_case 0 "${runner[@]}" test --locked -- --target-dir runner-dir
arguments=$(cat "$WXELE_FAKE_LOG")
[[ "$arguments" == *"$project/target"* && "$arguments" == *$'--\n--target-dir\nrunner-dir'* ]]
run_case 2 "${runner[@]}" build --target-dir elsewhere
WXELE_CARGO_RESERVED_BYTES=5000000000 run_case 2 "${runner[@]}" check
WXELE_FAKE_MODE=exit42 run_case 42 "${runner[@]}" check
WXELE_FAKE_DU_MODE=once run_case 0 "${runner[@]}" check
[[ -f "$WXELE_FAKE_DU_MARKER" ]]
before=$(wc -l <"$WXELE_FAKE_LOG")
WXELE_FAKE_DU_MODE=always run_case 1 "${runner[@]}" check
[[ "$(wc -l <"$WXELE_FAKE_LOG")" == "$before" ]]
truncate -s 2000000 "$project/target/probe"
truncate -s 100000 "$project/target/dependency"
WXELE_CARGO_RESERVED_BYTES=4999000000 run_case 0 "${runner[@]}" check --release
[[ ! -e "$project/target/probe" && -f "$project/source-sentinel" && -f "$project/target/dependency" ]]
[[ "$(cat "$WXELE_FAKE_LOG")" == *$'--package\nwxele\n--release'* ]]
truncate -s 750000 "$project/target/probe"
truncate -s 100000 "$project/target/dependency"
WXELE_CARGO_RESERVED_BYTES=4998800000 run_case 0 "${runner[@]}" test --release -- --no-run
[[ -f "$project/target/probe" && -f "$project/target/dependency" ]]
[[ "$(cat "$test_root/output")" != *'Reclaiming wxele output'* ]]
WXELE_CARGO_RESERVED_BYTES=4999000000 WXELE_FAKE_MODE=replace \
    run_case 0 "${runner[@]}" test --release -- --no-run
[[ ! -e "$project/target/probe" && -f "$project/target/dependency" && -f "$project/target/replacement" ]]
[[ "$(cat "$test_root/output")" == *'Reclaiming wxele output'* ]]
rm -- "$project/target/replacement"
truncate -s 750000 "$project/target/probe"
WXELE_CARGO_RESERVED_BYTES=4999000000 run_case 0 "${runner[@]}" test --release --no-run
[[ ! -e "$project/target/probe" && -f "$project/target/dependency" ]]
[[ "$(cat "$test_root/output")" == *'Reclaiming wxele output'* ]]
truncate -s 750000 "$project/target/probe"
WXELE_CARGO_RESERVED_BYTES=4999000000 WXELE_FAKE_MODE=replace \
    run_case 0 "${runner[@]}" build --release
[[ ! -e "$project/target/probe" && -f "$project/target/dependency" && -f "$project/target/replacement" ]]
[[ "$(cat "$test_root/output")" == *'Reclaiming wxele output to leave room for temporary build files.'* ]]
rm -- "$project/target/replacement"
truncate -s 1570000000 "$project/target/probe"
WXELE_CARGO_RESERVED_BYTES=3100000000 WXELE_FAKE_MODE=replace WXELE_FAKE_REPLACEMENT_BYTES=350000000 \
    run_case 0 "${runner[@]}" build --release
[[ ! -e "$project/target/probe" && -f "$project/target/dependency" ]]
[[ "$(stat -c %s "$project/target/replacement")" == 350000000 ]]
[[ "$(cat "$test_root/output")" == *'Reclaiming wxele output to leave room for temporary build files.'* ]]
rm -- "$project/target/replacement"
truncate -s 2000000 "$project/target/dependency"
WXELE_CARGO_RESERVED_BYTES=4999000000 run_case 0 "${runner[@]}" check
[[ ! -e "$project/target/dependency" && -f "$project/source-sentinel" ]]
WXELE_CARGO_RESERVED_BYTES=4999000000 WXELE_FAKE_MODE=grow WXELE_FAKE_LATE="$test_root/late1" \
    run_case 75 "${runner[@]}" test
[[ "$(cat "$test_root/output")" == *'Cargo was stopped at the combined 5 GB limit: target '* ]]
[[ ! -e "$project/target/probe" ]]
rm -- "$WXELE_FAKE_DU_MARKER"
WXELE_CARGO_RESERVED_BYTES=4999000000 WXELE_FAKE_MODE=finish_during_measure \
    WXELE_FAKE_DU_MODE=finish_during_measure run_case 0 "${runner[@]}" check
[[ -f "$WXELE_FAKE_DU_MARKER" && ! -e "$project/target/probe" ]]
truncate -s 1000000 "$test_root/other/probe"
WXELE_CARGO_RESERVED_BYTES=4998000000 WXELE_CARGO_OTHER_TARGET="$test_root/other" \
    WXELE_FAKE_MODE=grow WXELE_FAKE_LATE="$test_root/late2" \
    run_case 75 "${runner[@]}" check
[[ ! -e "$project/target/probe" && "$(stat -c %s "$test_root/other/probe")" == 1000000 ]]
WXELE_CARGO_RESERVED_BYTES=4998000000 WXELE_CARGO_OTHER_TARGET="$test_root/other" \
    WXELE_FAKE_MODE=grow_during_external_scan WXELE_FAKE_DU_MODE=slow_external \
    WXELE_FAKE_LATE="$test_root/late_scan" run_case 75 "${runner[@]}" check
[[ -f "$WXELE_FAKE_DU_MARKER.started" && ! -e "$test_root/late_scan" && ! -e "$project/target/probe" ]]
ln -- "$test_root/other/probe" "$test_root/other/hardlink"
truncate -s 100000 "$project/target/dependency"
before=$(wc -l <"$WXELE_FAKE_LOG")
WXELE_CARGO_RESERVED_BYTES=4998000000 WXELE_CARGO_OTHER_TARGET="$test_root/other" \
    run_case 75 "${runner[@]}" check
[[ "$test_root/other/probe" -ef "$test_root/other/hardlink" ]]
[[ -f "$project/target/dependency" && "$(wc -l <"$WXELE_FAKE_LOG")" == "$before" ]]
rm -- "$test_root/other/hardlink"
WXELE_CARGO_OTHER_TARGET="$test_root/other/target" run_case 0 "${runner[@]}" check
[[ ! -e "$test_root/other/target" ]]
WXELE_CARGO_OTHER_TARGET="$test_root/other/typo" run_case 2 "${runner[@]}" check
WXELE_CARGO_OTHER_TARGET="$test_root/other/target" WXELE_CARGO_RESERVED_BYTES=4999000000 \
    WXELE_FAKE_MODE=create_other_target run_case 75 "${runner[@]}" check
[[ "$(stat -c %s "$test_root/other/target/probe")" == 2000000 ]]
mkdir -- "$test_root/cache one" "$test_root/cache two"
truncate -s 1000000 "$test_root/cache one/registry"
truncate -s 1000000 "$test_root/cache two/registry"
WXELE_CARGO_CACHE_DIRS="$test_root/cache one:$test_root/cache two" WXELE_CARGO_RESERVED_BYTES=4998500000 \
    run_case 75 "${runner[@]}" check
[[ "$(stat -c %s "$test_root/cache one/registry")" == 1000000 ]]
[[ "$(stat -c %s "$test_root/cache two/registry")" == 1000000 ]]
WXELE_CARGO_CACHE_DIRS="$project" run_case 2 "${runner[@]}" check
WXELE_CARGO_CACHE_DIRS="$test_root/cache one" WXELE_CARGO_RESERVED_BYTES=4998500000 \
    WXELE_FAKE_MODE=grow_cache WXELE_FAKE_CACHE="$test_root/cache one" WXELE_FAKE_LATE="$test_root/late_cache" \
    run_case 75 "${runner[@]}" check
[[ ! -e "$project/target/probe" && "$(stat -c %s "$test_root/cache one/registry")" == 2000000 ]]
WXELE_CARGO_RESERVED_BYTES=4999000000 WXELE_FAKE_MODE=create_default_cache \
    run_case 75 "${runner[@]}" check
[[ "$(stat -c %s "$CARGO_HOME/registry/probe")" == 2000000 ]]
WXELE_FAKE_MODE=redirect_default_cache run_case 1 "${runner[@]}" check
[[ "$(cat "$test_root/output")" == *'Unexpected Cargo cache path:'* ]]
[[ -L "$CARGO_HOME/registry" && -f "$CARGO_HOME/registry-original/probe" ]]
rm -- "$CARGO_HOME/registry"
mv -- "$CARGO_HOME/registry-original" "$CARGO_HOME/registry"
before=$(wc -l <"$WXELE_FAKE_LOG")
WXELE_CARGO_EXTRA_CACHE_DIRS="$test_root/cache two" WXELE_CARGO_RESERVED_BYTES=4997500000 \
    run_case 75 "${runner[@]}" check
[[ "$(wc -l <"$WXELE_FAKE_LOG")" == "$before" ]]
WXELE_CARGO_EXTRA_CACHE_DIRS="$CARGO_HOME/registry" run_case 2 "${runner[@]}" check
rmdir -- "$project/target"
ln -s -- "$test_root/other" "$project/target"
run_case 2 "${runner[@]}" check
[[ "$(stat -c %s "$test_root/other/probe")" == 1000000 ]]
rm -- "$project/target"
mkdir -- "$project/target"
WXELE_FAKE_DU_MODE=fail_during_build WXELE_FAKE_MODE=fail_local_measurement \
    WXELE_FAKE_DU_MARKER="$test_root/du-failed-during-build" \
    WXELE_FAKE_LATE="$test_root/late_measurement" run_case 1 "${runner[@]}" check
[[ "$(cat "$test_root/output")" == *'Cargo was stopped because its target size could not be measured.'* ]]
allocated_cache="$test_root/allocated"
mkdir -- "$allocated_cache"
for file in {1..64}; do printf x >"$allocated_cache/$file"; done
apparent=$(du -sb -- "$allocated_cache")
allocated=$(du -s -B1 -- "$allocated_cache")
apparent=${apparent%%[[:space:]]*}
allocated=${allocated%%[[:space:]]*}
(( apparent < allocated ))
before=$(wc -l <"$WXELE_FAKE_LOG")
WXELE_CARGO_CACHE_DIRS="$allocated_cache" WXELE_CARGO_RESERVED_BYTES="$((5000000000 - (apparent + allocated) / 2))" \
    run_case 75 "${runner[@]}" check
[[ "$(wc -l <"$WXELE_FAKE_LOG")" == "$before" && "$(cat "$allocated_cache/1")" == x ]]
mkdir -- "$test_root/empty-cache"
truncate -s 500000 "$project/target/unreclaimed"
WXELE_CARGO_CACHE_DIRS="$test_root/empty-cache" WXELE_CARGO_RESERVED_BYTES=4999900000 \
    WXELE_FAKE_MODE=exit42 run_case 75 "${runner[@]}" check
[[ "$(cat "$test_root/output")" == *'Cargo target still exceeds its budget after cleanup.'* ]]
[[ "$(stat -c %s "$project/target/unreclaimed")" == 500000 ]]
sleep 8
[[ ! -e "$test_root/late1" && ! -e "$test_root/late2" && ! -e "$test_root/late_cache" && ! -e "$test_root/late_measurement" ]]
[[ "$(cat "$project/source-sentinel")" == keep && "$(cat "$test_root/other/sentinel")" == other ]]
printf '%s\n' '32 Linux build-budget checks passed (arguments, validation, exit status, test cache reuse, pre-build and test relink headroom, scoped and full cleanup, process groups, combined budget, newly created targets and Cargo caches, allocated bytes, unreclaimed files, symlinks, hard links, measurement retries and failures, slow external measurement and build completion during measurement).'
