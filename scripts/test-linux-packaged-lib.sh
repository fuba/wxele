#!/usr/bin/env bash
# Run the Rust library harness with release fonts and an independent X clipboard.
set -euo pipefail
if [[ $# -lt 2 || $# -gt 3 || (${3:-} != '' && ${3:-} != --all) ]]; then
    echo "usage: $0 <wxele-library-test-executable> <release-fonts-directory> [--all]" >&2
    exit 2
fi
binary=$(realpath -e -- "$1")
fonts=$(realpath -e -- "$2")
for face in Carlito-Regular.ttf NotoColorEmoji.ttf NotoSansCJK-Regular.ttc NotoSerifCJK-Regular.ttc; do
    [[ -s "$fonts/$face" ]] || { echo "Missing release font: $face" >&2; exit 1; }
done
unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY
export WXELE_TEST_PACKAGED_FONT_DIR="$fonts"
export WXELE_TEST_EMOJI_FONT="$fonts/NotoColorEmoji.ttf"
cases=(
    app::format_editor_tests::native_clipboard_cut_paste_updates_the_saved_spreadsheet_formula
    layout::font_fallback::tests::packaged_cjk_axis_labels_use_the_workbook_chart_style_in_preview_and_print
    layout::font_fallback::tests::packaged_cjk_is_used_by_print_shaping
    layout::font_fallback::tests::packaged_combining_fallback_covers_the_original_vietnamese_cluster
    layout::font_fallback::tests::flag_pairs_prefer_the_color_emoji_font
)
inventory=$("$binary" --list --include-ignored)
for name in "${cases[@]}"; do
    grep -Fxq "$name: test" <<< "$inventory" || { echo "Missing library test: $name" >&2; exit 1; }
done
args=(--exact "${cases[@]}" --test-threads=1)
if [[ ${3:-} == --all ]]; then
    args=(--test-threads=3)
fi
exec xvfb-run -a -s '-screen 0 1600x1000x24 -nolisten tcp' \
    "$binary" --include-ignored "${args[@]}"
