# Wxele rendering patch

Upstream: iced-rs/iced, `iced_graphics` 0.14.0, `graphics/` at commit
`3997291f318a8bc06fa522f5579836fb3feb94df` (published crates.io source).

The editor render reference in `src/text/editor.rs` keeps an
independent snapshot of its shaped cosmic-text buffer. If the original editor
allocation has expired, `upgrade()` reconstructs a render-only editor from that
snapshot. This fixes text disappearing when a screenshot replays an earlier
render tree after a UI update replaced the editor's internal allocation.

Holding a strong reference to the live editor allocation is intentionally avoided:
the editor requires unique ownership during input handling. Snapshot storage is
owned by render references and released with them. Snapshotting adds a buffer
copy per editor draw; the normal application does not subscribe to continuous
animation frames. Continuous frames are used only in capture mode.

For italic or oblique text, visible grapheme clusters that shape to a missing
glyph are retried with upright font fallback and synthetic italic rendering.
This preserves glyphs on systems with upright fonts for those scripts, while
retaining real italic glyphs where available. The helper in `src/text.rs` is
shared by the editor and Linux plain paragraphs in `src/text/paragraph.rs`,
including the measurement and rendering of single-line inputs.

Regression coverage: `tests/editor_render.rs` checks initial Unicode shaping and
render references surviving an editor edit and drop. Actual Iced GPU captures of
the document and slide views provide visual verification.

No JavaScript, Node.js, C/C++ renderer, or new runtime engine is introduced.

The scoped visible_line_starts helper reports the first shaped row of each
visible logical line during editor drawing. The DOCX gutter uses those positions
to follow wrapping and scrolling without inserting labels into editable text.
No positions or document data are retained after the draw call.
