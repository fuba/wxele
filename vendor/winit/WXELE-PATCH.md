# Wxele patch

This copy comes from the crates.io release of winit 0.30.13. The X11 event
processor handles legacy scroll buttons 4–7 on press and skips their release,
so a press/release pair generates one scroll step.

The web platform sources are omitted. Wxele uses winit on native desktop
targets, and the standalone UI Wasm module does not depend on winit.
