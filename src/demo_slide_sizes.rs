use std::path::Path;
use wxele::{formats, model::*, slides::SlideSize};
pub fn generate(dir: &Path) -> wxele::Result<()> {
    for (name, size) in [
        (
            "標準比率のスライド.pptx",
            SlideSize {
                width: 9_144_000,
                height: 6_858_000,
            },
        ),
        (
            "縦長のスライド.pptx",
            SlideSize {
                width: 6_858_000,
                height: 9_144_000,
            },
        ),
        (
            "端数寸法のスライド.pptx",
            SlideSize {
                width: 10_000_001,
                height: 7_000_003,
            },
        ),
    ] {
        let mut doc = Document::new(Kind::Presentation);
        doc.slide_size = size;
        if let Content::Slides(slides) = &mut doc.content {
            slides[0].title = "スライド寸法を保持".into();
            slides[0].body = "日本語 中文 한국어\nTiếng Việt / é e\u{301}\nUnicode 🦀".into();
        }
        formats::save(&mut doc, &dir.join(name))?;
    }
    Ok(())
}
