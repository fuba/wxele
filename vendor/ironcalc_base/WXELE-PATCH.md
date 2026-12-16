# Wxele patch for ironcalc_base 0.9.1

Defined names can evaluate scalar literals, aliases and expressions with absolute
references. The parsed representation retains the expression AST, including
references returned by INDEX/OFFSET. Sheet-local expressions use their defining
worksheet. Reentrant names and chains deeper than 128 report a circular-name
error instead of recursing indefinitely. Relative named expressions remain
unsupported. Existing reference and LAMBDA behavior is preserved.
Worksheet-qualified names have a separate lexer token and AST node retaining
both the qualifier's worksheet and the resolved name's scope. Evaluation,
reference arguments, stringification, formula movement and worksheet/name
renaming preserve this distinction. Mixed A1 references and R1C1 reference
suffixes retain their reference grammar. Missing qualifier worksheets evaluate
to #REF!, including in SHEET; missing qualified names evaluate to #NAME?.
The A1 identifier validator accepts a Unicode alphabetic first character,
allowing Japanese defined names to be evaluated and edited.

The parser tracks lexical LET/LAMBDA bindings separately from workbook names.
Parameters and LET declarations can shadow a defined name; subsequent uses
resolve to the lexical variable, including case variants. LET binding values
retain the previous scope, and immediate LAMBDA call arguments retain the
caller's scope. Nested scopes are restored after parsing. `NamedVariable::name`
exposes the lexical spelling to Wxele's transactional name-reference editor.
Regression coverage is in `tests/defined_names.rs`.

`Model::evaluate_chart_reference` evaluates without inserting a worksheet cell.
It returns a typed range, number, text, spreadsheet error, or unsupported result.
Workbook-qualified chart names explicitly select the global definition even
when the chart's worksheet has a local name with the same spelling. Reference
results retain the target worksheet and bounds, including INDEX/OFFSET results.
`ChartReferenceValue` is re-exported by the crate. This adds no processing engine
or dependency; Wxele uses the existing Rust evaluator for chart bindings.

Source: the published crates.io `ironcalc_base` 0.9.1 source package, originally from https://github.com/ironcalc/ironcalc/.
The original MIT / Apache-2.0 licenses and third-party notices are included unchanged.

`Model::evaluate_formula` visibility changed from `pub(crate)` to `pub` in `src/model.rs`.
This existing numeric evaluator uses the specified sheet and an A1 context without writing any workbook cell.
Wxele uses it for conditional-formatting interpolation thresholds. Evaluation semantics are unchanged.

No JavaScript, Node.js, or non-Rust calculation engine is introduced.
The vendored build script uses the package version for `INFO("release")` and
watches the manifest. The source archive has no upstream `.git` directory.

Upstream package Git revision: `eb9ca75bd99160c17902359d2d87225c4571c468` (from `.cargo_vcs_info.json`).
Original `src/model.rs` SHA-256: `51BD4F29270949E77D27ED16DD6D223B1DF500BD17F4E30A84CB1402F7E53E34`.

SUM/COUNT/COUNTA with an omitted argument list now return their empty-aggregation result (0), consistent with MIN/MAX and with a BIFF8 PtgMissArg encoding of an omitted aggregate argument. This avoids internal-only argument-count errors in the cached result when saving such formulas. Covered by tests/xls_formulas.rs.

`Model::set_text_number_formatter` lets Wxele supply its date display formatter to numeric `TEXT` calls. Scalar and array values use the same callback. Unhandled formats use the upstream formatter.

`format_number_with_digit_padding` lets the cell renderer identify spaces
produced by unused `?` digits. The existing `format_number` entry point keeps
returning ordinary spaces for those positions.

`INDEX` now separates reference evaluation from value evaluation. Reference
arguments retain a single-cell range instead of eagerly reading its value;
ordinary value calls still return the selected cell value. The source argument
is evaluated as a reference, including a single-cell source and nested INDEX
calls. This fixes chart names that project a dynamic rectangle when its height
shrinks to one row. Regression coverage is in `src/chart_names.rs` and the
application chart-series tests, including rename, Save As and row insertion.

`Parser::set_workbook_aliases` and `Model::set_workbook_aliases` let the caller
supply trusted names of the current workbook. Qualified-name AST nodes retain
whether the qualifier identifies a workbook or a worksheet. An actual worksheet
with the same spelling takes precedence; an unrecognized external qualifier
remains an error. Nested workbook-qualified references select the global name
without falling back to a worksheet-local shadow. Stringification retains the
qualifier for transactional rename/delete. `SHEET` also evaluates dynamic named
references before reporting their worksheet. No external workbook is fetched.
Regression coverage is in `src/chart_names.rs` and `src/app/series.rs`.

Chart reference evaluation also exposes evaluated arrays with their row/column
boundaries. Array constants are absolute named expressions; chart callers can
validate their shape and point budget without inserting cells or discarding the
original defined-name formula. Array string literals decode doubled quotes when
parsed and escape them when stringified, so named arrays retain quoted text
through edits and save/reopen. The application uses linear arrays for chart
series and preserves sparse numeric point indices. Regression coverage is in
`src/chart_names.rs`, `src/app/series.rs`, `src/app.rs`, and the additional chart
series tests.

On desktop platforms the internal time zone name `System` selects the local
clock via chrono for TODAY and NOW. Explicit IANA zones keep their own offsets.
Wxele uses System for calculation, worksheet edits and pivot calculations.
The package smoke test checks uncached formulas against local time. The Linux
date shortcut workflow also checks both XLSX and XLS in Tokyo and Honolulu.

SUBTOTAL checks the parsed expressions of referenced cells for nested
subtotals inside functions and operators. This prevents a rounded or
error-handled subtotal from being added again by an enclosing total.
The application tests XLS and XLSX round trips in `src/app.rs` and
`src/formats/xlsx.rs`, including manual row hiding and print area sizing.

The defined-name validator accepts the spill operator on a single absolute
cell reference. This allows INDEX column projections of a live XLSX spill
in chart sources without accepting relative or computed anchors.

SEARCH uses Unicode case-insensitive matching on the original cell text so
case conversion cannot shift character positions. Unanchored wildcards include
in-cell line breaks. Anchored lookup criteria keep their existing behavior.

Expose the existing Function enum so the BIFF8 compiler can construct
equivalent legacy expressions without serializing and reparsing formulas.
