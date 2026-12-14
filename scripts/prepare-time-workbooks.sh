#!/usr/bin/env bash
# Generate the three saved workbooks used by -TimeWorkbookDirectory.
set -euo pipefail
binary=$(realpath "${1:?Specify a Wxele executable}")
directory=$(realpath -m "${2:?Specify a new output directory}")
test -x "$binary"
mkdir -- "$directory"
cd "$(dirname "$0")/.."
WXELE_TEST_WORKBOOK="$directory/clock-entry.xlsx" bash scripts/test-linux-date-entry.sh "$binary"
WXELE_TEST_WORKBOOK="$directory/clock-converted.xlsx" bash scripts/test-linux-convert-dates.sh "$binary" tsv
WXELE_TEST_WORKBOOK="$directory/clock-summary.xlsx" bash scripts/test-linux-filtered-summary.sh "$binary" hours
