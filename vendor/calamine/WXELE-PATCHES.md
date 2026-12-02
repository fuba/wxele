# Local calamine changes

Based on calamine 0.38.0, copyright Johann Tuffe and contributors, MIT license (LICENSE-MIT.md).

The crate is included as a Cargo path patch. It is entirely Rust and keeps the upstream dependency/features configuration.

Changes in src/xls.rs:
- Retain each BIFF8 Lbl worksheet scope when rebuilding cell formulas that use PtgName. Prefix local names with the owning worksheet (quoted and escaped), without changing public defined-name metadata. Read scope bytes across continuation fragments after validating the Lbl header.
- Restore standalone integer, floating-point, boolean, and BIFF8 string constants in defined-name metadata. Reuse the Unicode decoder and escape embedded formula quotes.
- Quote and escape sheet names when exposing 3-D defined-name references through workbook metadata, including Unicode names with spaces and apostrophes.
- Validate the complete operand length of defined-name PtgRefErr3d and PtgAreaErr3d tokens for every data class before reading their sheet indices. Truncated XLS inputs return errors through the workbook reader.
- Decode BIFF8 ColRelU independent column-relative (bit 14) / row-relative (bit 15) flags for ordinary and 3-D cells/ranges; avoid row-65536 overflow.
- Resolve both ends of 3-D sheet ranges through ExternSheet XTI and quote sheet names, doubling apostrophes.
- Decode BIFF5 3-D operand layouts without treating them as BIFF8.
- Escape quotes when rebuilding formula string literals.
- Correct the swapped PtgGe (0x0C) / PtgGt (0x0D) comparison strings; test equality boundaries for all comparison operators.
- Read formula STRING continuations with the existing DBCS reader, rather than dropping continuation characters.
- Validate Date1904 record length and reject undefined date mode values.

Changes in src/utils.rs:
- Use one argument for the fixed-arity LENB formula token, as specified by MS-XLS Ftab.

The upstream 0.38.0 PtgStr UTF-16 length fix was already present and is preserved. Wxele integration tests additionally check emitted BIFF bytes against MS-XLS reference flags and IF offsets, typed caches, Unicode/quote literals, cross-sheet references, and multi-save recalculation.

Reference: https://learn.microsoft.com/en-us/openspecs/office_file_formats/ms-xls/6e5eed10-5b77-43d6-8dd0-37345f8654ad

Additional BIFF8 print-name interoperability:
- Concatenate ExternSheet CONTINUE payloads before decoding XTI entries.
- Read Lbl name/formula boundaries using the encoded name length, validate truncated headers/formulas, and retain continued payloads.
- Bounds-check fixed-size defined-name reference operands before decoding.
