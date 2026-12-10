#!/usr/bin/env bash
# Linux/WSL alternative when PowerShell 7 is unavailable.
set -euo pipefail

command=${1:-}
case "$command" in
    build|check|test|clippy|run) ;;
    *) printf '%s\n' 'Usage: bash scripts/cargo-limited-linux.sh build|check|test|clippy|run [Cargo arguments]' >&2; exit 2 ;;
esac
workspace=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)
target="$workspace/target"
other="${WXELE_CARGO_OTHER_TARGET:-}"
reserved="${WXELE_CARGO_RESERVED_BYTES:-0}"
if [[ ! "$reserved" =~ ^(0|[1-9][0-9]{0,9})$ ]] || (( reserved >= 5000000000 )); then
    printf '%s\n' 'WXELE_CARGO_RESERVED_BYTES must be from 0 through 4999999999.' >&2
    exit 2
fi
validate_target() {
    [[ ! -L "$target" && "$(realpath -m -- "$target")" == "$workspace/target" ]] ||
        { printf '%s\n' 'Unexpected Cargo target path; no cleanup was performed.' >&2; return 2; }
}
validate_target
if [[ -n "$other" ]]; then
    other=${other%/}
    if [[ "$other" != /* || -L "$other" || ( -e "$other" && ! -d "$other" ) ]]; then
        printf '%s\n' 'WXELE_CARGO_OTHER_TARGET must be an absolute directory or an uncreated target.' >&2
        exit 2
    fi
    if [[ ! -e "$other" && ( "${other##*/}" != target || ! -d "${other%/*}" ) ]]; then
        printf '%s\n' 'An uncreated target must be named target and have an existing parent.' >&2
        exit 2
    fi
    other=$(realpath -m -- "$other")
    [[ "$other" != / && "$other" != "$target" && "$other" != "$target/"* && "$target" != "$other/"* ]] ||
        { printf '%s\n' 'Managed and other target directories must be disjoint.' >&2; exit 2; }
fi
cache_dirs=()
if [[ -n "${WXELE_CARGO_CACHE_DIRS:-}" ]]; then
    IFS=: read -r -a requested_caches <<< "$WXELE_CARGO_CACHE_DIRS"
else
    cargo_root=${CARGO_HOME:-"$HOME/.cargo"}
    [[ "$cargo_root" == /* ]] || cargo_root="$workspace/$cargo_root"
    requested_caches=("$cargo_root/registry" "$cargo_root/git")
fi
default_cache_count=0
if [[ -z "${WXELE_CARGO_CACHE_DIRS:-}" ]]; then
    default_cache_count=${#requested_caches[@]}
fi
if [[ -n "${WXELE_CARGO_EXTRA_CACHE_DIRS:-}" ]]; then
    IFS=: read -r -a extra_caches <<< "$WXELE_CARGO_EXTRA_CACHE_DIRS"
    requested_caches+=("${extra_caches[@]}")
fi
for index in "${!requested_caches[@]}"; do
    cache=${requested_caches[index]}
    [[ "$cache" == /* && ( -d "$cache" || ( "$index" -lt "$default_cache_count" && ! -e "$cache" && ! -L "$cache" ) ) ]] ||
        { printf '%s\n' 'Cargo cache overrides and extra cache paths require existing absolute directories.' >&2; exit 2; }
    cache=$(realpath -m -- "$cache")
    for directory in "$target" "$other" "${cache_dirs[@]}"; do
        [[ -z "$directory" || ( "$cache" != / && "$cache" != "$directory" && "$cache" != "$directory/"* && "$directory" != "$cache/"* ) ]] ||
            { printf '%s\n' 'Cargo target and cache directories must be disjoint.' >&2; exit 2; }
    done
    cache_dirs+=("$cache")
done
cd -- "$workspace"
exec 9>>"$workspace/.wxele-cargo-build.lock"
flock 9

args=()
clean_scope=()
scope_value=false
managed_target=${target//\\/\\\\}
managed_target=${managed_target//\"/\\\"}
managed=(--target-dir "$target" --config "build.build-dir=\"$managed_target\"")
separator=false
for arg in "$@"; do
    if ! "$separator"; then
        case "$arg" in
            --) args+=("${managed[@]}"); separator=true ;;
            --target-dir|--target-dir=*|--build-dir|--build-dir=*|--out-dir|--out-dir=*|--artifact-dir|--artifact-dir=*)
                printf '%s\n' 'Cargo output directories are managed by this wrapper.' >&2; exit 2 ;;
        esac
        if "$scope_value"; then
            clean_scope+=("$arg")
            scope_value=false
        else
            case "$arg" in
                --target|--profile) clean_scope+=("$arg"); scope_value=true ;;
                --target=*|--profile=*|--release|-r) clean_scope+=("$arg") ;;
            esac
        fi
    fi
    args+=("$arg")
done
if ! "$separator"; then args+=("${managed[@]}"); fi

measure() {
    local path=$1
    shift
    if [[ ! -e "$path" ]]; then printf '0\n'; return 0; fi
    local apparent allocated attempt
    # Cargo can rename or remove a temporary file while du is walking target.
    # Retry the whole scan. Partial totals cannot be used for the budget.
    for attempt in 1 2 3; do
        if apparent=$(du "$@" --bytes --summarize --dereference-args -- "$path" 2>&1) &&
            allocated=$(du "$@" --block-size=1 --summarize --dereference-args -- "$path" 2>&1); then
            apparent=${apparent%%[[:space:]]*}
            allocated=${allocated%%[[:space:]]*}
            if [[ "$apparent" =~ ^[0-9]+$ && "$allocated" =~ ^[0-9]+$ ]]; then
                printf '%s\n' "$((apparent > allocated ? apparent : allocated))"
                return 0
            fi
        fi
        if (( attempt < 3 )); then sleep 0.2; fi
    done
    printf 'Could not measure Cargo target %s: %s %s\n' "$path" "$apparent" "${allocated:-}" >&2
    return 1
}
measure_targets() {
    validate_target || return $?
    other_bytes=0
    if [[ -n "$other" ]]; then
        if [[ -L "$other" || ( -e "$other" && ! -d "$other" ) ]]; then
            printf 'Unexpected other Cargo target path: %s\n' "$other" >&2
            return 2
        fi
        other_bytes=$(measure "$other" --count-links) || return $?
    fi
    cache_bytes=0
    local cache bytes
    for cache in "${cache_dirs[@]}"; do
        if [[ -L "$cache" || ( -e "$cache" && ! -d "$cache" ) ]]; then
            printf 'Unexpected Cargo cache path: %s\n' "$cache" >&2
            return 2
        fi
        bytes=$(measure "$cache" --count-links) || return $?
        cache_bytes=$((cache_bytes + bytes))
    done
    # Windows cache scans from WSL can take longer than a link. Sample the
    # active target after them so the new budget is checked against recent output.
    validate_target || return $?
    own_bytes=$(measure "$target") || return $?
    limit=$((5000000000 - reserved - other_bytes - cache_bytes))
}
clean_target() {
    validate_target || return $?
    cargo clean "${managed[@]}" --package wxele "${clean_scope[@]}" || return $?
    measure_targets || return $?
    if (( own_bytes > limit )); then
        validate_target || return $?
        cargo clean "${managed[@]}" || return $?
    fi
}
prepare_target_capacity() {
    # A linker can briefly have both the old and replacement output present.
    # Reclaim the selected profile's project output before starting when the
    # remaining space is below both 20% of the budget and 384 MB.
    # A Linux release relink can overlap more than 256 MB of project output.
    local available=$((limit - own_bytes))
    if (( available < limit / 5 && available < 384000000 )); then
        local scope=( "${clean_scope[@]}" ) arg
        local has_profile=false
        for arg in "${scope[@]}"; do
            case "$arg" in
                --profile|--profile=*|--release|-r) has_profile=true ;;
            esac
        done
        if ! "$has_profile"; then scope+=(--profile dev); fi
        validate_target || return $?
        printf '%s\n' 'Reclaiming wxele output to leave room for temporary build files.'
        cargo clean "${managed[@]}" --package wxele "${scope[@]}" || return $?
        measure_targets || return $?
    fi
}
build_pid=
target_monitor_pid=
build_started=false
monitor_local_target() {
    local capacity=$1 bytes
    while kill -0 "$build_pid" 2>/dev/null; do
        sleep 1
        if ! kill -0 "$build_pid" 2>/dev/null; then return 0; fi
        if ! bytes=$(measure "$target"); then
            if ! kill -0 "$build_pid" 2>/dev/null; then return 0; fi
            printf '%s\n' 'Cargo was stopped because its target size could not be measured.' >&2
            stop_build
            return 1
        fi
        if (( bytes > capacity )) && kill -0 "$build_pid" 2>/dev/null; then
            printf 'Cargo was stopped at the combined 5 GB limit: target %s bytes, target budget %s bytes.\n' \
                "$bytes" "$capacity" >&2
            stop_build
            return 75
        fi
    done
}
stop_build() {
    if [[ -n "$build_pid" ]]; then
        kill -TERM -- "-$build_pid" 2>/dev/null || :
        sleep 0.2
        kill -KILL -- "-$build_pid" 2>/dev/null || :
        wait "$build_pid" 2>/dev/null || :
        build_pid=
    fi
}
stop_target_monitor() {
    if [[ -n "$target_monitor_pid" ]]; then
        kill "$target_monitor_pid" 2>/dev/null || :
        wait "$target_monitor_pid" 2>/dev/null || :
        target_monitor_pid=
    fi
}
finish() {
    local status=$?
    trap - EXIT INT TERM
    set +e
    stop_build
    stop_target_monitor
    if ! "$build_started"; then exit "$status"; fi
    if ! measure_targets; then exit 1; fi
    if (( own_bytes > limit )); then
        printf '%s\n' 'The 5000000000 byte combined target budget was exceeded; cleaning managed output.' >&2
        clean_target || exit 1
        status=75
    fi
    if (( limit <= 0 )); then
        status=75
    fi
    exit "$status"
}
trap finish EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
measure_targets
if (( limit <= 0 )); then
    printf '%s\n' 'Other reserved output has used the entire 5 GB budget.' >&2
    exit 75
fi
if (( own_bytes > limit )); then clean_target; measure_targets; fi
# Cargo may relink a test executable after a source or configuration change.
prepare_target_capacity
if (( limit <= 0 )); then exit 75; fi
if (( own_bytes > limit )); then
    printf '%s\n' 'Cargo target still exceeds its budget after cleanup.' >&2
    exit 75
fi
printf 'Managed target budget: %s bytes; other target: %s; extra caches: %s; reserved: %s.\n' "$limit" "$other_bytes" "$cache_bytes" "$reserved"
setsid cargo "${args[@]}" &
build_pid=$!
build_started=true
monitor_local_target "$limit" &
target_monitor_pid=$!
next_check=$((SECONDS + 5))
while kill -0 "$build_pid" 2>/dev/null; do
    sleep 1
    if (( SECONDS >= next_check )); then
        if ! kill -0 "$build_pid" 2>/dev/null; then break; fi
        measure_targets
        if ! kill -0 "$build_pid" 2>/dev/null; then break; fi
        if (( limit <= 0 || own_bytes > limit )); then
            printf 'Cargo was stopped at the combined 5 GB limit: target %s bytes, target budget %s bytes.\n' \
                "$own_bytes" "$limit" >&2
            exit 75
        fi
        next_check=$((SECONDS + 5))
    fi
done
if wait "$build_pid"; then status=0; else status=$?; fi
build_pid=
if wait "$target_monitor_pid"; then
    :
else
    status=$?
fi
target_monitor_pid=
exit "$status"
