#!/usr/bin/env bash
# Run from a source checkout against an unpacked release. Each child uses its
# own X server, private app state and disposable copies of input documents.
set -euo pipefail
binary=$(realpath "${1:?Specify a Wxele executable}")
fixtures=
if [[ -n ${2:-} ]]; then fixtures=$(realpath "$2"); fi
cd "$(dirname "$0")/.."
test -x "$binary"
if [[ -z ${fixtures:-} ]]; then
    fixtures=$(mktemp -d)
    trap 'rm -rf -- "$fixtures"' EXIT
    cp examples/見積書.xlsx "$fixtures/edited.xlsx"
    cp examples/見積書.xls "$fixtures/edited.xls"
    cp examples/案内状.docx "$fixtures/edited.docx"
    cp examples/案内状.doc "$fixtures/edited.doc"
    cp examples/紹介.pptx "$fixtures/edited.pptx"
    cp research/compatibility-fixtures/apache-poi/basic_test_ppt_file.ppt "$fixtures/edited.ppt"
fi
for ext in xlsx xls docx doc pptx ppt; do
    test -r "$fixtures/edited.$ext" || { echo "Missing edited.$ext" >&2; exit 2; }
done
for tool in xvfb-run xdotool xclip python3; do
    command -v "$tool" >/dev/null || { echo "Missing $tool" >&2; exit 2; }
done
unset WAYLAND_DISPLAY DISPLAY
export ICED_BACKEND=tiny-skia
# Optional independent lanes for isolated X servers. Run all lanes to cover the suite.
lane=${WXELE_TEST_LANE:-1}
lanes=${WXELE_TEST_LANES:-1}
if ! [[ $lane =~ ^[1-9][0-9]?$ && $lanes =~ ^[1-9][0-9]?$ ]] || ((lane > lanes)); then
    echo "Invalid test lane $lane of $lanes" >&2
    exit 2
fi
case_number=0
failures=()
passed=0
run_case() {
    case_number=$((case_number + 1))
    if (( (case_number - 1) % lanes != lane - 1 )); then return 0; fi
    local name=$1
    shift
    local label
    printf -v label '%q ' "$name" "$@"
    label=${label% }
    echo "Running $label"
    if bash "scripts/test-linux-$name.sh" "$binary" "$@"; then
        passed=$((passed + 1))
    else
        failures+=("$label")
        echo "FAILED $label" >&2
    fi
}
if ((lane == 1)); then
    python3 -B scripts/test-output-parity.py "$binary"
fi
run_case previous-formats "$fixtures"
run_case sheet-duplicate
run_case sheet-tab-copy
run_case document-tabs
run_case insert-details
run_case frozen-xls-chart "" expanded
run_case shape-drag textbox
run_case shape-drag single
run_case chart-drag single
run_case drawing-ribbon single
run_case formula-guide mouse
run_case formula-cache
run_case ranked-sales
run_case spill-print
run_case spill-print sales
run_case spill-print chart
run_case excel-pivots "" spill
run_case preview-cell xlsx
run_case preview-cell xls
run_case preview-cell workbook
run_case preview-cell current
run_case preview-cell find
run_case preview-cell address
run_case preview-cell address-zoom
run_case preview-cell find-zoom
run_case preview-cell current examples/月次報告書.docx
run_case preview-cell current examples/紹介.pptx
run_case print-margins xlsx
run_case print-margins xls
run_case print-margins xls drag
run_case print-margins xlsx drag
run_case print-exclude xlsx
run_case print-exclude xlsx last-row
run_case print-exclude xlsx last-column
run_case print-exclude xlsx both
run_case print-exclude xlsx dimension-keys
run_case print-exclude xls
run_case print-fit preview
run_case print-fit selection
run_case print-fit selection "" xls
run_case print-fit selection-paper
run_case print-fit selection-paper "" xls
run_case print-fit selection-titles
run_case print-fit selection-titles "" xls
run_case print-fit orientation
run_case print-fit paper
run_case print-fit paper "" xls
run_case print-fit margins
run_case print-fit margins "" xls
run_case print-fit center
run_case print-fit center "" xls
run_case print-fit titles
run_case print-fit titles "" xls
run_case paste-values keyboard
run_case paste-values saved-filter
run_case paste-values date-system
run_case paste-values number-formats
run_case paste-values formulas
for mode in protected protected-format protected-rapid menu-styles menu-layout menu-values menu-values-text menu-nonblank menu-nonblank-text menu-transpose-text menu-transpose menu-transpose-values menu-formulas menu-insert-rows menu-insert-columns; do
    run_case paste-values "$mode"
done
run_case convert-dates tsv
run_case data-ribbon
run_case filtered-summary details
run_case filtered-summary hours
run_case search-options case
run_case search-options wildcard
run_case search-options visible
run_case search-options merged
run_case search-options protected
run_case search-options width
run_case single-row-home
run_case home-width
run_case sheet-ruby-size
run_case linked-summary xlsx refresh
run_case linked-summary xls refresh
run_case word-paste-table rich
run_case word-paste-table range-ruby
run_case word-paste-table pages
run_case word-paste-table append
run_case word-paste-table grow
run_case word-paste-table widen
run_case word-paste-table expanded
run_case word-paste-table multiline
run_case word-paste-table parts
run_case word-paste-table paragraphs
run_case word-paste-table paste-paragraphs
run_case table-sort
run_case table-sort header
run_case table-sort saved-filter
run_case table-sort cleared-unique
run_case table-sort unique
run_case table-sort append
run_case table-sort paste
run_case table-sort append combo
run_case table-sort paste combo
run_case table-sort unique combo
run_case table-sort append hierarchy
run_case table-sort paste hierarchy
run_case table-sort unique hierarchy
run_case table-sort append ordinal
run_case table-sort paste ordinal
run_case table-sort unique ordinal
run_case table-sort append scatter
run_case table-sort append bubble
run_case table-sort paste scatter
run_case table-sort unique scatter
run_case table-sort paste bubble
run_case table-sort unique bubble
run_case bubble-blanks
run_case bubble-blanks 125
run_case bubble-blanks 150
run_case roster names
run_case roster kana
run_case roster kana single
run_case roster-xlsx
run_case roster-xlsx update
run_case edit-ruby
run_case stamped-estimate "" xls
run_case edge-selection
run_case edge-selection horizontal-page
run_case range-drag resize
run_case range-drag layout
run_case range-drag widths
run_case range-drag widths-heading
run_case range-drag heights
run_case range-drag heights-heading
run_case range-drag implicit
run_case range-drag freeze
run_case range-drag freeze-print
run_case range-drag freeze-dynamic
run_case range-drag edge
run_case range-drag merged
run_case range-drag covered
run_case range-drag paste
run_case calendar-fill edge
run_case calendar-fill labels
run_case calendar-fill filtered
run_case roster multiline
run_case roster paste
run_case roster break
run_case roster inline
run_case roster range
run_case unfilter sheet
run_case unfilter table
run_case unfilter protected-sheet
run_case unfilter protected-table
run_case auto-sum aggregates
run_case auto-sum separated
run_case auto-sum fragmented-average
run_case auto-sum fragmented-min
run_case auto-sum fragmented-max
run_case auto-sum status-details
run_case auto-sum stable-controls
run_case auto-sum counta
run_case auto-sum counta-filter
run_case auto-sum counta-cleared
run_case auto-sum counta-below
run_case auto-sum counta-table
run_case auto-sum aggregate-units
run_case auto-sum subtotals
run_case auto-sum saved-filter
run_case auto-sum filtered-tail
run_case column-filter keyboard
run_case column-filter sort
run_case column-filter fill
run_case column-filter workbook
run_case column-filter save-sheet
run_case column-filter save-table
run_case column-filter save-report
run_case column-filter save-report-table
run_case column-filter save-report-blank
run_case transpose xlsx
run_case transpose xls
run_case invoice "" xlsx calculated
run_case invoice "" xls calculated
run_case invoice "" xlsx context
run_case invoice "" xlsx detail
run_case invoice "" xls detail
run_case invoice "" xlsx pages
run_case invoice "" xls pages
run_case invoice "" xlsx compact
run_case invoice "" xls compact
run_case monthly-sales 2024-02
run_case monthly-sales 2025-02
run_case monthly-sales 2026-04
run_case monthly-sales existing
run_case monthly-sales offline
run_case date-shortcuts Asia/Tokyo
run_case date-shortcuts Pacific/Honolulu
run_case hide-dimensions
run_case xlsx-source
run_case shared-strings
run_case workbook-styles
run_case format-shortcuts
for gesture in mouse reverse handle filter125 header125; do
    run_case product-list examples/売上集計.xlsx "$gesture"
done
for name in session-recovery previous-version product-list household; do
    run_case "$name" examples/売上集計.xlsx
done
for name in text-table column-filter filter-search search-options word-width slide-width validation numeric-validation range-entry merged-entry sequential-entry invoice roster monthly-sales \
    invitation report word-shortcuts word-outline word-lists word-paste-table word-picture slide-show slide-navigation excel-pivots pivot-duplicate excel-charts chart-drag shape-drag drawing-ribbon frozen-xls-chart legacy-estimate \
    new-summary data-pages filtered-summary date-entry print-fit print-criteria paste-values visible-copy auto-sum reading-order duplicates split-column convert-numbers convert-dates fill-blanks calendar-fill range-drag filter-months split-ruby font-preference current-region formula-guide filtered-pdf picture-fit estimate stamped-estimate; do
    run_case "$name"
done
if [[ ${WXELE_TEST_JAPANESE_IME:-0} == 1 ]]; then
    run_case japanese-ime
    run_case ime-roundtrip
fi
if ((passed == 0 && ${#failures[@]} == 0)); then echo "Empty test lane" >&2; exit 2; fi
echo "Passed $passed workflows, failed ${#failures[@]}"
if (( ${#failures[@]} )); then
    printf 'Failed workflow: %s\n' "${failures[@]}" >&2
    exit 1
fi
