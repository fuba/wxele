#!/usr/bin/env bash
# Retain the verified editing results for cross-platform print checks.
set -euo pipefail
binary=$(realpath "${1:?Specify a Wxele executable}")
output=$(realpath -m "${2:?Specify a new output directory}")
cd "$(dirname "$0")/.."
mkdir -- "$output"
collect() {
    local name=$1 test=$2
    shift 2
    WXELE_WORKFLOW_COPY="$output/$name" bash "scripts/test-linux-$test.sh" "$binary" "$@"
    test -s "$output/$name"
}
collect edited-estimate.xlsx picture-fit
collect edited-roster.xlsx japanese-ime
collect edited-monthly.xlsx monthly-sales existing
collect edited-legacy.xls legacy-estimate
collect edited-summary.xlsx new-summary
collect linked.xlsx linked-summary xlsx
collect linked.xls linked-summary xls
