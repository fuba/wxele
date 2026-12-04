# Wxele raster placement patch

Upstream is iced-rs/iced, `iced_tiny_skia` 0.14.1, `tiny_skia/` at commit
`0ecf60664df7b8ac7d7aef5f7279d5323027f693`.

Raster drawing translates the destination origin in logical coordinates before
scaling the source pixmap. Converting the origin to an integer source coordinate
rounded it by as much as one scaled source pixel. This was especially visible
when stretching a single pixel into spreadsheet selection edges and fills.

Text editor rendering applies the editor clip to glyph ink. The editor's
viewport can fit inside the clip while a partly visible line extends beyond it.

For fragmented updates, the compositor paints the union of the affected
rectangles once when grouping leaves more than four regions. Each region would
otherwise traverse the software renderer's scene separately.
